//! Safety envelope around every stage that may change the display layout.
//!
//! Order matters: prove the machine is safe, get consent, let the rescue tool snapshot the native
//! layout, arm its watchdog, and only then run the stage. However the stage ends (success, failed
//! check, Ctrl+C, panic) the rescue tool decides whether the layout is back to normal. If this
//! process itself dies, the watchdog does the same from outside.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::console::{Answer, Console, Reply};
use crate::decide::{already_mirrored, displays_from, plan_for, Plan};
use crate::lang::Lang;
use crate::perdeon::{self, Daemon, Perdeon};
use crate::report::{Recorder, Recovery, Status};
use crate::rescue::{Rescue, Verdict, Watchdog};
use crate::{host, interrupt, preflight, report, testcard};

/// Seconds kept free at the end of the watchdog budget for quitting, verifying and reporting.
const CLOSING_MARGIN: u64 = 60;

/// The stage must stop now. The reason is already recorded as a check.
#[derive(Debug)]
pub struct Stop;

pub type Step<T = ()> = Result<T, Stop>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NoConsent,
    OtherPerdeon,
    ProcessListUnavailable,
    DisplaysUnavailable,
    AlreadyMirrored,
    RescueUnsupported,
    SnapshotFailed,
    BaselineMismatch,
    WatchdogNotReady,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::NoConsent => "no_consent",
            Self::OtherPerdeon => "other_perdeon_running",
            Self::ProcessListUnavailable => "process_list_unavailable",
            Self::DisplaysUnavailable => "displays_unavailable",
            Self::AlreadyMirrored => "displays_already_mirrored",
            Self::RescueUnsupported => "rescue_unsupported_in_this_session",
            Self::SnapshotFailed => "rescue_snapshot_failed",
            Self::BaselineMismatch => "rescue_baseline_mismatch",
            Self::WatchdogNotReady => "watchdog_not_ready",
        }
    }

    pub fn explain(self, lang: Lang) -> &'static str {
        let (tr, en) = match self {
            Self::NoConsent => (
                "Onay verilmedi, bu yüzden hiçbir şey değiştirilmedi.",
                "No consent was given, so nothing was changed.",
            ),
            Self::OtherPerdeon => (
                "Bu bilgisayarda çalışan bir Perdeon var. Test onunla çakışmasın diye başlatılmadı.\n  Perdeon'u kapatın (perdeon quit), sonra bu testi yeniden açın.",
                "Another Perdeon is running. Quit it (perdeon quit) and start this test again.",
            ),
            Self::ProcessListUnavailable => (
                "Çalışan programlar listelenemedi. Başka bir Perdeon olmadığından emin olunamadığı için test başlatılmadı.",
                "The process list is unavailable, so it cannot be proven that no other Perdeon runs.",
            ),
            Self::DisplaysUnavailable => (
                "Ekranlar okunamadı. Testi uzaktan bağlantıyla değil, bilgisayarın kendi masaüstünden açın.",
                "The displays could not be read. Run the test from the local desktop session.",
            ),
            Self::AlreadyMirrored => (
                "Ekranlarınız şu anda aynı görüntüyü gösteriyor (yansıtma açık).\n  Ekran ayarlarından \"Genişlet\" seçeneğini açın, sonra testi yeniden başlatın.",
                "Your displays are mirrored right now. Switch to \"Extend\" and start the test again.",
            ),
            Self::RescueUnsupported => (
                "Bu oturum türünde ekran düzenini Perdeon'dan bağımsız geri getirecek bir sistem aracı yok.\n  Kurtarma garantisi olmadan ekranlara dokunulmaz. Salt okunur testi yine kullanabilirsiniz.",
                "This session has no OS-native way to restore the layout, so the displays are not touched.\n  The read-only test still works.",
            ),
            Self::SnapshotFailed => (
                "Ekran düzeninin yedeği alınamadı. Yedek olmadan test başlatılmaz.",
                "The display layout could not be backed up. The test does not run without a backup.",
            ),
            Self::BaselineMismatch => (
                "Alınan yedek, ekranların şu anki haliyle aynı çıkmadı. Güvenli olmadığı için test başlatılmadı.",
                "The backup does not match the current layout, so the test was not started.",
            ),
            Self::WatchdogNotReady => (
                "Güvenlik bekçisi başlatılamadı. Bekçi olmadan test başlatılmaz.",
                "The safety watchdog could not be started. The test does not run without it.",
            ),
        };
        lang.pick(tr, en)
    }
}

pub struct Options {
    pub perdeon: PathBuf,
    pub rescue: PathBuf,
    pub timeout_secs: u64,
    pub consent_flag: bool,
}

pub enum End {
    Finished,
    Refused,
}

/// Everything a stage needs. Only available after all safety preconditions hold.
pub struct Guarded<'a> {
    pub ui: &'a Console,
    pub rec: &'a Recorder,
    pub perdeon: &'a Perdeon,
    pub rescue: &'a Rescue,
    pub config: PathBuf,
    pub displays: usize,
    capabilities: Value,
    daemon: Option<Daemon>,
    watchdog: Watchdog,
    deadline: Instant,
}

pub struct Stage {
    /// Body of the isolated `config.toml`, given the TOML-quoted path of the test poster.
    pub config: fn(&str) -> String,
    /// What will happen on screen, shown before the user is asked for consent.
    pub intro: fn(Lang) -> String,
    pub run: fn(&mut Guarded) -> Step,
}

/// Set while a stage may have changed the displays; the panic hook then restores them.
static ARMED: Mutex<Option<Rescue>> = Mutex::new(None);

fn set_armed(value: Option<Rescue>) {
    *ARMED.lock().unwrap_or_else(|p| p.into_inner()) = value;
}

/// Runs before unwinding or abort. Release builds use `panic = "abort"`, so this hook, not
/// `catch_unwind`, is the reliable place to restore the displays.
pub fn install_panic_hook(recorder: Recorder, report: PathBuf, lang: Lang) {
    std::panic::set_hook(Box::new(move |info| {
        let ui = Console::new(lang, false);
        ui.say(
            "\n  Test aracında beklenmeyen bir hata oldu.",
            "\n  The test tool hit an unexpected error.",
        );
        // The panicking thread may hold the recorder lock; `try_render` tells whether it is free.
        let recorder = recorder.try_render().is_some().then_some(&recorder);
        if let Some(rec) = recorder {
            rec.check(
                "internal_error",
                Status::Fail,
                Duration::ZERO,
                &info.to_string(),
            );
        }
        let armed = ARMED.try_lock().ok().and_then(|mut slot| slot.take());
        if let Some(rescue) = armed {
            ui.say(
                "  Ekranlar geri getiriliyor, lütfen bekleyin...",
                "  Restoring the displays, please wait...",
            );
            perdeon::kill_running_daemon();
            let recovery = recover(&rescue);
            if recovery == Recovery::Restored {
                let _ = rescue.mark_done();
            }
            if let Some(rec) = recorder {
                rec.update(|r| set_recovery(r, recovery));
            }
            tell_recovery(&ui, recovery);
        }
        if let Some(rec) = recorder {
            let _ = rec.write_to(&report);
        }
        std::process::exit(1);
    }));
}

fn set_recovery(r: &mut report::Report, recovery: Recovery) {
    r.safety.recovery = recovery;
    r.safety.final_native_layout_ok = Some(recovery != Recovery::Failed);
}

/// Restores the native layout and lets the rescue tool confirm it. Ignores further interrupts.
fn recover(rescue: &Rescue) -> Recovery {
    for _ in 0..2 {
        let restored = rescue.restore();
        let verified = rescue.verify_until(Verdict::Ok);
        if restored.verdict == Verdict::Ok && verified.verdict == Verdict::Ok {
            return Recovery::Restored;
        }
    }
    Recovery::Failed
}

fn tell_recovery(ui: &Console, recovery: Recovery) {
    match recovery {
        Recovery::NotNeeded => {}
        Recovery::Restored => ui.say(
            "  Ekran düzeni ilk haline getirildi ve doğrulandı.",
            "  The display layout was restored and verified.",
        ),
        Recovery::Failed => ui.say(
            "  Ekran düzeni doğrulanamadı. Bu pencere kapanınca güvenlik bekçisi bir kez daha dener.\n  Düzelmezse 0-KURTARMA dosyasını çalıştırın.",
            "  The layout could not be verified. The watchdog tries again when this window closes.\n  If that does not help, run 0-KURTARMA.",
        ),
    }
}

/// Runs `stage` inside the safety envelope and records everything in `rec`.
pub fn run(ui: &Console, rec: &Recorder, opts: &Options, stage: &Stage) -> Result<End> {
    let perdeon = Perdeon::new(&opts.perdeon)?;
    let (capabilities, displays) = match inspect(rec, &perdeon) {
        Ok(found) => found,
        Err(refusal) => return Ok(refuse(ui, rec, refusal)),
    };
    if let Err(refusal) = require_no_other_perdeon(rec) {
        return Ok(refuse(ui, rec, refusal));
    }

    ui.line("");
    ui.line(&(stage.intro)(ui.lang));
    let consent = if opts.consent_flag {
        "flag"
    } else if ui.interactive && ui.typed_consent() {
        "typed"
    } else {
        "none"
    };
    rec.update(|r| r.safety.consent = consent.into());
    if consent == "none" {
        return Ok(refuse(ui, rec, Refusal::NoConsent));
    }

    let root = host::rescue_root().context("no home directory for the rescue snapshot")?;
    rec.hide(&root.to_string_lossy(), "<rescue>");
    let rescue = Rescue::new(&opts.rescue, &root)?;
    ui.say(
        "  Ekran düzeni yedekleniyor...",
        "  Backing up the display layout...",
    );
    let watchdog = match prepare_rescue(rec, &rescue, opts.timeout_secs) {
        Ok(watchdog) => watchdog,
        Err(refusal) => return Ok(refuse(ui, rec, refusal)),
    };

    let config = perdeon.dir().join("test-config.toml");
    let poster = perdeon.dir().join("test-poster.png");
    testcard::write(&poster)?;
    let quoted = serde_json::to_string(&poster.to_string_lossy()).context("quote poster path")?;
    std::fs::write(&config, (stage.config)(&quoted)).context("write test config")?;

    set_armed(Some(rescue.clone()));
    let mut guarded = Guarded {
        ui,
        rec,
        perdeon: &perdeon,
        rescue: &rescue,
        config,
        displays,
        capabilities,
        daemon: None,
        watchdog,
        deadline: Instant::now() + Duration::from_secs(opts.timeout_secs - CLOSING_MARGIN),
    };
    // Consent can take minutes; look again right before the first change.
    let outcome = match require_no_other_perdeon(rec) {
        Ok(()) => (stage.run)(&mut guarded),
        Err(refusal) => {
            set_armed(None);
            rescue.mark_done()?;
            return Ok(refuse(ui, rec, refusal));
        }
    };
    let Guarded {
        daemon,
        mut watchdog,
        ..
    } = guarded;
    let left_running = daemon.is_some();
    drop(daemon);
    rescue.clear_daemon_pid();
    finish(
        ui,
        rec,
        &rescue,
        &mut watchdog,
        outcome.is_err() || left_running,
    )?;
    set_armed(None);
    Ok(End::Finished)
}

fn refuse(ui: &Console, rec: &Recorder, refusal: Refusal) -> End {
    rec.update(|r| r.safety.refusal = Some(refusal.code().into()));
    ui.line("");
    ui.line(&format!("  {}", refusal.explain(ui.lang)));
    End::Refused
}

/// Reads capabilities and displays, hides monitor names, and rejects unusable starting points.
fn inspect(rec: &Recorder, perdeon: &Perdeon) -> Result<(Value, usize), Refusal> {
    if let Ok(out) = perdeon.version() {
        record_version(rec, &out.stdout);
    }
    let capabilities = perdeon.query(&["capabilities"]);
    record_capabilities(rec, &capabilities.data);
    let displays = perdeon.query(&["displays"]);
    if !displays.ok {
        return Err(Refusal::DisplaysUnavailable);
    }
    let slots = record_displays(rec, &displays.data);
    if already_mirrored(&slots) {
        return Err(Refusal::AlreadyMirrored);
    }
    match slots.iter().filter(|s| s.connected).count() {
        0 => Err(Refusal::DisplaysUnavailable),
        connected => Ok((capabilities.data, connected)),
    }
}

pub fn record_version(rec: &Recorder, stdout: &str) -> Option<String> {
    let version = stdout.split_whitespace().last()?.to_string();
    rec.update(|r| r.perdeon_version.clone_from(&version));
    Some(version)
}

pub fn record_capabilities(rec: &Recorder, data: &Value) {
    let text = |key: &str| data[key].as_str().unwrap_or("unknown").to_string();
    rec.update(|r| {
        r.host.compositor = text("display_server");
        r.host.desktop_environment = text("desktop_environment");
        r.host.is_xwayland = data["is_xwayland"].as_bool().unwrap_or(false);
        for (name, entry) in data.as_object().into_iter().flatten() {
            if let Some(state) = entry["state"].as_str() {
                r.capabilities.insert(name.clone(), state.to_string());
            }
        }
    });
}

pub fn record_displays(rec: &Recorder, data: &Value) -> Vec<report::DisplaySlot> {
    let displays = displays_from(data);
    for (name, slot) in &displays {
        rec.hide(name, &slot.slot);
    }
    let slots: Vec<_> = displays.into_iter().map(|(_, slot)| slot).collect();
    rec.update(|r| r.displays.clone_from(&slots));
    slots
}

fn require_no_other_perdeon(rec: &Recorder) -> Result<(), Refusal> {
    let scan = preflight::scan().map_err(|_| Refusal::ProcessListUnavailable)?;
    rec.update(|r| {
        r.safety.process_scan = scan.method.into();
        r.safety.other_perdeon_running = Some(scan.other_running);
    });
    if scan.other_running {
        return Err(Refusal::OtherPerdeon);
    }
    Ok(())
}

/// Snapshot, immediate self-check, watchdog. Nothing has been changed yet when this returns.
fn prepare_rescue(rec: &Recorder, rescue: &Rescue, limit: u64) -> Result<Watchdog, Refusal> {
    match rescue.snapshot().verdict {
        Verdict::Ok => rec.update(|r| r.safety.native_snapshot_taken = true),
        Verdict::Unsupported => return Err(Refusal::RescueUnsupported),
        _ => return Err(Refusal::SnapshotFailed),
    }
    match rescue.verify().verdict {
        Verdict::Ok => rec.update(|r| r.safety.native_snapshot_verified = true),
        Verdict::Unsupported => return Err(Refusal::RescueUnsupported),
        _ => return Err(Refusal::BaselineMismatch),
    }
    let watchdog = rescue
        .arm_watchdog(limit)
        .map_err(|_| Refusal::WatchdogNotReady)?;
    rec.update(|r| r.safety.watchdog_armed = true);
    Ok(watchdog)
}

/// Common end of every guarded stage: the native layout must match, whatever happened before.
fn finish(
    ui: &Console,
    rec: &Recorder,
    rescue: &Rescue,
    watchdog: &mut Watchdog,
    stopped_early: bool,
) -> Result<()> {
    let needs_recovery = stopped_early
        || rec.snapshot().checks.iter().any(|c| {
            c.status == Status::Fail && !c.id.starts_with("human_") && !c.id.ends_with("_honest")
        })
        || rescue.verify_until(Verdict::Ok).verdict != Verdict::Ok;
    let recovery = if needs_recovery {
        ui.say(
            "  Ekranlar geri getiriliyor, lütfen bekleyin...",
            "  Restoring the displays, please wait...",
        );
        recover(rescue)
    } else {
        Recovery::NotNeeded
    };
    rec.update(|r| set_recovery(r, recovery));
    tell_recovery(ui, recovery);
    if recovery == Recovery::Failed {
        // No `done` marker: the watchdog stays armed and acts as soon as this process ends.
        return Ok(());
    }

    let started = Instant::now();
    rescue.mark_done()?;
    let gone = watchdog.wait_gone();
    let acted = rescue.rescued();
    rec.update(|r| r.safety.watchdog_acted = acted.is_some());
    let (status, detail) = match (&acted, gone) {
        (Some(why), _) => (Status::Fail, format!("the watchdog acted: {why}")),
        (None, false) => (Status::Fail, "the watchdog ignored the done marker".into()),
        (None, true) => (Status::Pass, "stood by and left without acting".into()),
    };
    ui.check(&rec.check("watchdog_idle", status, started.elapsed(), &detail));
    Ok(())
}

impl Guarded<'_> {
    pub fn capability(&self, name: &str) -> &str {
        self.capabilities[name]["state"]
            .as_str()
            .unwrap_or("unknown")
    }

    pub fn plan(&self, capability: &str) -> Plan {
        plan_for(self.capability(capability), self.displays)
    }

    pub fn note(&self, id: &'static str, status: Status, took: Duration, detail: &str) {
        self.ui.check(&self.rec.check(id, status, took, detail));
    }

    /// Records a check whose failure makes continuing pointless or unsafe.
    pub fn must(&self, id: &'static str, ok: bool, took: Duration, detail: &str) -> Step {
        let status = if ok { Status::Pass } else { Status::Fail };
        self.note(id, status, took, detail);
        if ok {
            Ok(())
        } else {
            Err(Stop)
        }
    }

    /// Stops when the user asked for it or the watchdog budget is nearly used up.
    pub fn keep_going(&self) -> Step {
        let reason = if interrupt::requested() {
            "stopped by the user or the system"
        } else if Instant::now() >= self.deadline {
            "time budget used up"
        } else {
            return Ok(());
        };
        self.note("stage_interrupted", Status::Fail, Duration::ZERO, reason);
        Err(Stop)
    }

    pub fn hold(&self, seconds: u64, tr: &str, en: &str) -> Step {
        test_hook("hold");
        self.ui.countdown(seconds, tr, en);
        self.keep_going()
    }

    /// Seconds to keep a state on screen: long enough for a person, short for automation.
    pub fn look(&self, seconds: u64) -> u64 {
        if self.ui.interactive {
            seconds
        } else {
            1
        }
    }

    /// Starts the isolated daemon and waits until it answers.
    pub fn start_daemon(&mut self) -> Result<Duration, String> {
        if !self.watchdog.alive() {
            return Err("the watchdog is gone, so nothing may be changed any more".into());
        }
        let rescue = self.rescue;
        let mut daemon = self
            .perdeon
            .start_daemon(&self.config, |pid| rescue.write_daemon_pid(pid))
            .map_err(|err| format!("{err:#}"))?;
        let ready = self.perdeon.wait_ready(&mut daemon, &self.config);
        self.daemon = Some(daemon);
        ready
    }

    pub fn kill_daemon(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            daemon.hard_kill();
        }
        self.rescue.clear_daemon_pid();
    }

    /// `perdeon quit`, then waits for the process to end by itself.
    pub fn quit_daemon(&mut self) -> Result<Duration, String> {
        let started = Instant::now();
        let reply = self.call(&["quit"]);
        let Some(mut daemon) = self.daemon.take() else {
            return Err("daemon was not running".into());
        };
        let left = daemon.wait_exit();
        let log = daemon.log_tail();
        drop(daemon);
        self.rescue.clear_daemon_pid();
        match (reply.ok, left) {
            (true, true) => Ok(started.elapsed()),
            (false, _) => Err(format!("quit failed: {}; {log}", reply.describe())),
            (true, false) => Err(format!("daemon ignored quit and was killed: {log}")),
        }
    }

    pub fn call(&self, args: &[&str]) -> perdeon::Reply {
        self.perdeon.call(&self.config, args)
    }

    /// Compares the native layout with the snapshot. This is the verdict that counts.
    pub fn must_match_snapshot(&self, id: &'static str) -> Step {
        let outcome = self.rescue.verify_until(Verdict::Ok);
        let ok = outcome.verdict == Verdict::Ok;
        let detail = if ok {
            "native layout equals the snapshot".to_string()
        } else {
            format!("native layout differs: {}", outcome.detail)
        };
        self.must(id, ok, outcome.took, &detail)
    }

    /// Asks the person at the desk. `good` is the answer that means the feature worked.
    pub fn ask(&self, id: &'static str, good: Answer, tr: &str, en: &str) -> Step {
        let started = Instant::now();
        let reply = if self.ui.interactive {
            self.ui.ask(tr, en)
        } else {
            Reply::NotAsked
        };
        let (status, detail) = judge_reply(reply, good);
        self.note(id, status, started.elapsed(), detail);
        self.keep_going()
    }
}

fn judge_reply(reply: Reply, good: Answer) -> (Status, &'static str) {
    match reply {
        Reply::Answer(Answer::Unsure) => (Status::Skip, "answer: cannot tell"),
        Reply::Answer(answer) => (
            if answer == good {
                Status::Pass
            } else {
                Status::Fail
            },
            if answer == Answer::Yes {
                "answer: yes"
            } else {
                "answer: no"
            },
        ),
        Reply::Silent => (Status::Skip, "no answer"),
        Reply::Interrupted => (Status::Skip, "interrupted"),
        Reply::NotAsked => (Status::Skip, "not asked: non-interactive run"),
    }
}

/// Lets the integration tests crash the harness while the displays are changed. Debug builds only.
fn test_hook(point: &str) {
    #[cfg(debug_assertions)]
    if std::env::var("PERDEON_QA_TEST_PANIC_AT").is_ok_and(|v| v == point) {
        panic!("test panic at {point}");
    }
    #[cfg(not(debug_assertions))]
    let _ = point;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_answers_are_judged_against_the_good_answer() {
        let status = |reply, good| judge_reply(reply, good).0;
        assert_eq!(
            status(Reply::Answer(Answer::Yes), Answer::Yes),
            Status::Pass
        );
        assert_eq!(status(Reply::Answer(Answer::No), Answer::Yes), Status::Fail);
        assert_eq!(status(Reply::Answer(Answer::No), Answer::No), Status::Pass);
        assert_eq!(status(Reply::Answer(Answer::Yes), Answer::No), Status::Fail);
        for silent in [
            Reply::Answer(Answer::Unsure),
            Reply::Silent,
            Reply::NotAsked,
        ] {
            assert_eq!(status(silent, Answer::Yes), Status::Skip);
        }
    }

    #[test]
    fn every_refusal_has_a_unique_code_and_both_texts() {
        let all = [
            Refusal::NoConsent,
            Refusal::OtherPerdeon,
            Refusal::ProcessListUnavailable,
            Refusal::DisplaysUnavailable,
            Refusal::AlreadyMirrored,
            Refusal::RescueUnsupported,
            Refusal::SnapshotFailed,
            Refusal::BaselineMismatch,
            Refusal::WatchdogNotReady,
        ];
        let codes: std::collections::HashSet<_> = all.iter().map(|r| r.code()).collect();
        assert_eq!(codes.len(), all.len());
        for refusal in all {
            assert_ne!(refusal.explain(Lang::Tr), refusal.explain(Lang::En));
        }
    }
}
