//! Layout stage: poster, mirroring, crash recovery and the independent rescue tool.

use std::time::Duration;

use serde_json::Value;

use crate::console::Answer;
use crate::decide::{judge_unsupported, Plan};
use crate::guarded::{Guarded, Stage, Step, Stop};
use crate::perdeon::Reply;
use crate::report::Status;
use crate::rescue::Verdict;

const INTRO_TR: &str = "\
  EKRAN DÜZENİ TESTİ (yaklaşık 2 dakika)
  - İkinci ekranda \"PERDEON TEST\" yazılı bir resim açılır.
  - Ekranlar birkaç kez, birkaç saniyeliğine aynı görüntüyü gösterir. Kısa karartılar normaldir.
  - Hiçbir tuşa basmasanız bile her şey kendiliğinden eski haline döner.
  - Başlamadan önce açık belgelerinizi kaydedin.";
const INTRO_EN: &str = "\
  DISPLAY LAYOUT TEST (about 2 minutes)
  - The second display shows a picture that says \"PERDEON TEST\".
  - The displays mirror each other a few times, for a few seconds. Short blackouts are normal.
  - Everything returns by itself, even if you press nothing.
  - Save your open documents first.";

pub const STAGE: Stage = Stage {
    config: |poster| super::guarded_config(poster, "disabled"),
    intro: |lang| lang.pick(INTRO_TR, INTRO_EN).to_string(),
    run,
};

const LOOK_SECS: u64 = 8;
const DRILL_SECS: u64 = 3;

fn run(g: &mut Guarded) -> Step {
    normal_run(g)?;
    crash_drill(g)?;
    rescue_drill(g)
}

fn normal_run(g: &mut Guarded) -> Step {
    g.ui.heading("1/3 Normal kullanım", "1/3 Normal use");
    let valid = g.call(&["config", "validate"]);
    g.must("test_config_valid", valid.ok, valid.took, &valid.describe())?;
    g.keep_going()?;
    start(g)?;

    let poster = show_poster(g)?;
    let mirror = show_mirror(g)?;
    quit(g)?;
    g.must_match_snapshot("native_layout_after_quit")?;
    ask_about_normal_run(g, poster, mirror)
}

fn start(g: &mut Guarded) -> Step {
    match g.start_daemon() {
        Ok(took) => g.must("daemon_start", true, took, "isolated daemon answers"),
        Err(why) => g.must("daemon_start", false, Duration::ZERO, &why),
    }
}

fn quit(g: &mut Guarded) -> Step {
    match g.quit_daemon() {
        Ok(took) => g.must(
            "daemon_quit",
            true,
            took,
            "quit accepted, process ended by itself",
        ),
        Err(why) => g.must("daemon_quit", false, Duration::ZERO, &why),
    }
}

fn mode_is(reply: &Reply, mode: &str) -> bool {
    reply.ok && reply.data["mode"] == mode
}

fn poster_windows(status: &Value) -> usize {
    status["poster_windows"].as_array().map_or(0, Vec::len)
}

/// Returns whether a person could have seen the poster.
fn show_poster(g: &Guarded) -> Step<bool> {
    let plan = g.plan("poster_surface");
    let reply = g.call(&["mode", "poster"]);
    let windows = poster_windows(&g.call(&["status"]).data);
    match plan {
        Plan::NoSecondDisplay => {
            g.note(
                "poster_shown",
                Status::Skip,
                reply.took,
                "only one display is connected",
            );
            return Ok(false);
        }
        Plan::ExpectUnsupported | Plan::ExpectPermission => {
            let (status, verdict) = judge_unsupported(reply.ok, &reply.error_code);
            let detail = format!("{verdict}; {}", reply.describe());
            g.note("poster_unsupported_honest", status, reply.took, &detail);
            return Ok(false);
        }
        Plan::Run => {}
    }
    let shown = mode_is(&reply, "poster") && windows > 0;
    let detail = format!("{}; poster surfaces: {windows}", reply.describe());
    let status = if shown { Status::Pass } else { Status::Fail };
    g.note("poster_shown", status, reply.took, &detail);
    g.hold(
        g.look(LOOK_SECS),
        "İkinci ekrana bakın: \"PERDEON TEST\" yazısı görünmeli. Kalan saniye:",
        "Look at the second display: it should say \"PERDEON TEST\". Seconds left:",
    )?;
    Ok(shown)
}

/// Returns whether a person could have seen the mirrored picture.
fn show_mirror(g: &Guarded) -> Step<bool> {
    match g.plan("mirroring") {
        Plan::NoSecondDisplay => {
            let why = "only one display is connected, nothing to mirror";
            g.note("mirror_on", Status::Skip, Duration::ZERO, why);
            return Ok(false);
        }
        Plan::ExpectUnsupported | Plan::ExpectPermission => {
            let reply = g.call(&["mode", "mirror"]);
            let (status, verdict) = judge_unsupported(reply.ok, &reply.error_code);
            let detail = format!("{verdict}; {}", reply.describe());
            g.note("mirror_unsupported_honest", status, reply.took, &detail);
            return Ok(false);
        }
        Plan::Run => {}
    }
    mirror_on(g)?;
    let native = g.rescue.verify_until(Verdict::Differs);
    let changed = native.verdict == Verdict::Differs;
    let detail = if changed {
        "the OS reports a layout that differs from the snapshot".to_string()
    } else {
        format!(
            "perdeon reports mirror, but the native layout did not change: {}",
            native.detail
        )
    };
    let status = if changed { Status::Pass } else { Status::Fail };
    g.note("mirror_native_changed", status, native.took, &detail);
    g.hold(
        g.look(LOOK_SECS),
        "Şimdi iki ekran aynı görüntüyü göstermeli. Kendiliğinden kapanacak. Kalan saniye:",
        "Both displays should show the same picture now. It ends by itself. Seconds left:",
    )?;
    let back = g.call(&["mode", "poster"]);
    let (ok, detail) = if refused_only_the_poster(g.plan("poster_surface"), &back) {
        let native = g.rescue.verify_until(Verdict::Ok);
        let detail = format!("no poster here, native layout: {}", native.detail);
        (native.verdict == Verdict::Ok, detail)
    } else {
        (mode_is(&back, "poster"), back.describe())
    };
    g.must("mirror_auto_return", ok, back.took, &detail)?;
    Ok(changed)
}

/// Where no poster can be shown, `mode poster` ends the mirror and still answers with an error.
/// Only the native layout can tell whether the displays really came back.
fn refused_only_the_poster(poster: Plan, reply: &Reply) -> bool {
    poster == Plan::ExpectUnsupported && reply.error_code == "UNSUPPORTED_CAPABILITY"
}

fn mirror_on(g: &Guarded) -> Step {
    g.keep_going()?;
    let reply = g.call(&["mode", "mirror"]);
    let ok = mode_is(&reply, "mirror");
    g.must("mirror_on", ok, reply.took, &reply.describe())
}

fn ask_about_normal_run(g: &Guarded, poster: bool, mirror: bool) -> Step {
    if poster {
        g.ask(
            "human_poster_visible",
            Answer::Yes,
            "İkinci ekranda \"PERDEON TEST\" yazılı resmi gördünüz mü?",
            "Did you see the \"PERDEON TEST\" picture on the second display?",
        )?;
        g.ask(
            "human_main_usable",
            Answer::Yes,
            "O sırada ana ekranınız normal ve kullanılabilir miydi?",
            "Was your main display normal and usable at that time?",
        )?;
    }
    if mirror {
        g.ask(
            "human_mirror_seen",
            Answer::Yes,
            "Sonra iki ekranda aynı görüntüyü gördünüz mü?",
            "Did both displays then show the same picture?",
        )?;
    }
    g.ask(
        "human_desktop_normal",
        Answer::Yes,
        "Şu anda masaüstü simgeleri ve pencereler eski yerlerinde mi?",
        "Are the desktop icons and windows back in their places now?",
    )
}

/// Brings the display into the most demanding state this machine supports, then kills perdeon.
fn change_and_kill(g: &mut Guarded) -> Step<&'static str> {
    g.keep_going()?;
    if let Err(why) = g.start_daemon() {
        g.note("daemon_start", Status::Fail, Duration::ZERO, &why);
        return Err(Stop);
    }
    let mode = if g.plan("mirroring") == Plan::Run {
        "mirror"
    } else {
        "poster"
    };
    let reply = g.call(&["mode", mode]);
    if !mode_is(&reply, mode) && g.displays >= 2 && g.plan("poster_surface") == Plan::Run {
        g.note("crash_drill", Status::Fail, reply.took, &reply.describe());
        return Err(Stop);
    }
    g.hold(
        g.look(DRILL_SECS),
        "Program birazdan bilerek aniden kapatılacak. Kalan saniye:",
        "The program will be killed on purpose. Seconds left:",
    )?;
    g.kill_daemon();
    Ok(mode)
}

/// Perdeon must repair the layout itself when it is started again after a crash.
fn crash_drill(g: &mut Guarded) -> Step {
    g.ui.heading("2/3 Ani kapanma denemesi", "2/3 Crash drill");
    if g.displays < 2 {
        let why = "only one display is connected, a crash leaves no layout to repair";
        g.note("crash_drill", Status::Skip, Duration::ZERO, why);
        return Ok(());
    }
    let mode = change_and_kill(g)?;
    let detail = format!("killed while in {mode} mode, then started again");
    match g.start_daemon() {
        Ok(took) => g.note("crash_drill", Status::Pass, took, &detail),
        Err(why) => return g.must("crash_drill", false, Duration::ZERO, &why),
    }
    if let Err(why) = g.quit_daemon() {
        return g.must("crash_native_layout", false, Duration::ZERO, &why);
    }
    g.must_match_snapshot("crash_native_layout")
}

/// The rescue tool must repair the layout without any help from perdeon.
fn rescue_drill(g: &mut Guarded) -> Step {
    g.ui.heading("3/3 Kurtarma aracı denemesi", "3/3 Rescue drill");
    let mode = change_and_kill(g)?;
    let before = g.rescue.verify().verdict;
    let restored = g.rescue.restore();
    let detail = format!(
        "killed while in {mode} mode; layout before rescue: {}; restore: {}",
        if before == Verdict::Differs {
            "changed"
        } else {
            "unchanged"
        },
        restored.detail
    );
    let ok = restored.verdict == Verdict::Ok;
    g.must("rescue_drill", ok, restored.took, &detail)?;
    g.must_match_snapshot("rescue_native_layout")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mode_counts_only_when_perdeon_confirms_it() {
        let reply = |ok, mode: &str| Reply {
            ok,
            data: json!({ "mode": mode }),
            ..Default::default()
        };
        assert!(mode_is(&reply(true, "mirror"), "mirror"));
        assert!(!mode_is(&reply(true, "poster"), "mirror"));
        assert!(!mode_is(&reply(false, "mirror"), "mirror"));
    }

    #[test]
    fn a_refused_poster_excuses_the_return_only_where_no_poster_is_possible() {
        let refused = |code: &str| Reply {
            error_code: code.into(),
            ..Default::default()
        };
        let unsupported = refused("UNSUPPORTED_CAPABILITY");
        assert!(refused_only_the_poster(
            Plan::ExpectUnsupported,
            &unsupported
        ));
        assert!(!refused_only_the_poster(Plan::Run, &unsupported));
        let broken = refused("DISPLAY_BACKEND_ERROR");
        assert!(!refused_only_the_poster(Plan::ExpectUnsupported, &broken));
    }

    #[test]
    fn poster_windows_are_counted_from_status() {
        assert_eq!(poster_windows(&json!({"poster_windows": ["a", "b"]})), 2);
        assert_eq!(poster_windows(&Value::Null), 0);
    }

    #[test]
    fn layout_config_disables_everything_that_could_interfere() {
        let text = (STAGE.config)("\"/tmp/x.png\"");
        for line in [
            "pointer_policy = \"disabled\"",
            "pointer_jail = false",
            "processes = []",
            "policy = \"disabled\"",
            "evacuate_windows = false",
            "background = \"/tmp/x.png\"",
        ] {
            assert!(text.contains(line), "missing {line}");
        }
    }
}
