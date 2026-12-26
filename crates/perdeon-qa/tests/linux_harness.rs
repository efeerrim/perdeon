//! End-to-end tests of the harness binary on Linux.
//!
//! Most tests use a fake perdeon and a fake rescue tool that share one file as "native layout", so
//! refusals, aborts and recoveries are exercised without a display. The ignored tests run the real
//! perdeon binary and the real rescue tool against a private Xvfb:
//!
//! ```text
//! cargo build --release -p perdeon
//! PERDEON_QA_TEST_BIN=target/release/perdeon cargo test -p perdeon-qa -- --ignored
//! ```
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{kill_process, test_kill_process, Pid, Signal};
use serde_json::Value;
use tempfile::TempDir;

const FAKES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake");

/// A private home, runtime directory, process list and fake native layout.
struct World {
    root: TempDir,
}

impl World {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home-of-tester", "run", "proc", "tmp"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        fs::write(root.path().join("layout"), "extended\n").unwrap();
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// The harness with an environment that contains nothing of the real user or session.
    fn harness(&self, stage: &str, perdeon: &Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_perdeon-qa"));
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.path("home-of-tester"))
            .env("USER", "tester")
            .env("TMPDIR", self.path("tmp"))
            .env("XDG_RUNTIME_DIR", self.path("run"))
            .env("FAKE_WORLD", self.root.path())
            .env("PERDEON_QA_TEST_PROC_ROOT", self.path("proc"))
            .args([stage, "--perdeon"])
            .arg(perdeon)
            .arg("--out")
            .arg(self.path("report.json"));
        cmd
    }

    fn guarded(&self, stage: &str, faults: &str) -> Command {
        let mut cmd = self.harness(stage, &Path::new(FAKES).join("perdeon.sh"));
        cmd.env("FAKE_FAULTS", faults)
            .arg("--rescue")
            .arg(Path::new(FAKES).join("rescue.sh"));
        cmd
    }

    fn unattended(&self, faults: &str) -> Command {
        let mut cmd = self.guarded("layout", faults);
        cmd.args(["--yes-change-layout", "--non-interactive"]);
        cmd
    }

    fn report(&self) -> Value {
        serde_json::from_str(&self.read("report.json")).expect("a readable report")
    }

    fn rescue_dir(&self) -> PathBuf {
        let root = self.path("home-of-tester/.local/state/perdeon-test");
        let mut dirs = fs::read_dir(root).unwrap();
        dirs.next().unwrap().unwrap().path()
    }

    fn daemon_is_dead(&self) -> bool {
        let pid = self.read("daemon").trim().parse().ok();
        pid.and_then(Pid::from_raw)
            .map_or(true, |pid| test_kill_process(pid).is_err())
    }

    /// Checks that must hold after every run, whatever happened in between.
    fn assert_healed(&self) {
        assert_eq!(self.read("layout"), "extended\n", "layout must be restored");
        // After a panic the killed daemon stays a zombie until its new parent reaps it.
        wait_for("the test daemon to be gone", Duration::from_secs(2), || {
            self.daemon_is_dead()
        });
        let report = self.read("report.json");
        for private in ["tester", "HDMI-9", "eDP-9"] {
            assert!(
                !report.contains(private),
                "report leaks {private}: {report}"
            );
        }
    }
}

fn check_status<'a>(report: &'a Value, id: &str) -> &'a str {
    let checks = report["checks"].as_array().unwrap();
    checks
        .iter()
        .rfind(|c| c["id"] == id)
        .map_or("absent", |c| c["status"].as_str().unwrap())
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("the harness exits by itself")
}

fn wait_for(what: &str, limit: Duration, mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + limit;
    while !condition() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn signal(child: &Child, signal: Signal) {
    let pid = Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
    kill_process(pid, signal).unwrap();
}

#[test]
fn full_run_with_two_displays_passes() {
    let world = World::new();
    let out = world.unattended("").output().unwrap();
    let report = world.report();
    assert_eq!(code(&out), 0, "{report:#}");
    for id in [
        "daemon_start",
        "poster_shown",
        "mirror_on",
        "mirror_native_changed",
        "mirror_auto_return",
        "daemon_quit",
        "native_layout_after_quit",
        "crash_drill",
        "crash_native_layout",
        "rescue_drill",
        "rescue_native_layout",
        "watchdog_idle",
    ] {
        assert_eq!(check_status(&report, id), "pass", "{id}");
    }
    assert_eq!(check_status(&report, "human_desktop_normal"), "skip");
    let safety = &report["safety"];
    assert_eq!(safety["consent"], "flag");
    assert_eq!(safety["watchdog_acted"], false);
    assert_eq!(safety["recovery"], "not_needed");
    assert_eq!(safety["final_native_layout_ok"], true);
    assert_eq!(world.read("starts").lines().count(), 4);
    world.assert_healed();
    assert_eq!(
        fs::read_dir(world.path("tmp")).unwrap().count(),
        0,
        "sandbox is removed"
    );
}

#[test]
fn one_display_skips_mirroring_but_still_drills_the_rescue_tool() {
    let world = World::new();
    let out = world.unattended("one-display").output().unwrap();
    let report = world.report();
    assert_eq!(code(&out), 0, "{report:#}");
    assert_eq!(check_status(&report, "mirror_on"), "skip");
    assert_eq!(check_status(&report, "crash_drill"), "skip");
    assert_eq!(check_status(&report, "native_layout_after_quit"), "pass");
    assert_eq!(check_status(&report, "rescue_native_layout"), "pass");
    world.assert_healed();
}

#[test]
fn unsafe_starting_points_are_refused_without_touching_anything() {
    for (faults, reason) in [
        ("rescue-unsupported", "rescue_unsupported_in_this_session"),
        ("snapshot-fails", "rescue_snapshot_failed"),
        ("baseline-differs", "rescue_baseline_mismatch"),
        ("watch-dies", "watchdog_not_ready"),
        ("start-mirrored", "displays_already_mirrored"),
    ] {
        let world = World::new();
        let out = world.unattended(faults).output().unwrap();
        assert_eq!(code(&out), 3, "{faults}");
        let report = world.report();
        assert_eq!(report["safety"]["refusal"], reason);
        assert_eq!(report["summary"]["result"], "refused");
        assert_eq!(world.read("starts"), "", "{faults}: no daemon may start");
        world.assert_healed();
    }
}

#[test]
fn a_running_perdeon_is_never_fought_with() {
    let world = World::new();
    fs::create_dir(world.path("proc/4242")).unwrap();
    fs::write(world.path("proc/4242/stat"), "4242 (perdeon) S 1 4242").unwrap();
    let out = world.unattended("").output().unwrap();
    assert_eq!(code(&out), 3);
    assert_eq!(world.report()["safety"]["refusal"], "other_perdeon_running");
    assert_eq!(
        world.read("rescue-calls"),
        "",
        "not even a snapshot is taken"
    );
    assert_eq!(world.read("starts"), "");
}

#[test]
fn a_live_control_socket_counts_as_a_running_perdeon() {
    let world = World::new();
    let socket = world.path("run/perdeon.sock");
    let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let out = world.unattended("").output().unwrap();
    assert_eq!(code(&out), 3);
    assert_eq!(world.report()["safety"]["refusal"], "other_perdeon_running");
}

#[test]
fn consent_needs_the_exact_word() {
    let run = |typed: &str| {
        let world = World::new();
        let mut child = world
            .guarded("layout", "rescue-unsupported")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(typed.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(code(&out), 3);
        let consent = world.report()["safety"]["consent"]
            .as_str()
            .unwrap()
            .to_string();
        (
            consent,
            world.report()["safety"]["refusal"]
                .as_str()
                .unwrap()
                .to_string(),
        )
    };
    assert_eq!(run("evet\nhayır\n\n"), ("none".into(), "no_consent".into()));
    assert_eq!(run(""), ("none".into(), "no_consent".into()));
    let accepted = ("typed".into(), "rescue_unsupported_in_this_session".into());
    assert_eq!(run("EVET\n"), accepted);

    let world = World::new();
    let out = world
        .guarded("layout", "")
        .arg("--non-interactive")
        .output()
        .unwrap();
    assert_eq!(code(&out), 3, "automation needs the explicit flag");
    assert_eq!(world.report()["safety"]["refusal"], "no_consent");
}

#[test]
fn failures_are_reported_and_the_layout_is_restored() {
    for (faults, failed_check) in [
        ("daemon-dies", "daemon_start"),
        ("mirror-fails", "mirror_on"),
        ("mirror-lies", "mirror_native_changed"),
        ("quit-leaves-mirrored", "native_layout_after_quit"),
    ] {
        let world = World::new();
        let out = world.unattended(faults).output().unwrap();
        let report = world.report();
        assert_eq!(code(&out), 1, "{faults}: {report:#}");
        assert_eq!(check_status(&report, failed_check), "fail", "{faults}");
        assert_eq!(report["safety"]["recovery"], "restored", "{faults}");
        world.assert_healed();
    }
}

#[test]
fn unsupported_mirroring_must_be_admitted_not_disguised() {
    let world = World::new();
    let out = world.unattended("mirror-unsupported").output().unwrap();
    let report = world.report();
    assert_eq!(code(&out), 0, "{report:#}");
    assert_eq!(check_status(&report, "mirror_unsupported_honest"), "pass");
    assert_eq!(check_status(&report, "crash_native_layout"), "pass");

    let world = World::new();
    let out = world
        .unattended("mirror-unsupported")
        .env("FAKE_UNSUPPORTED_CODE", "DAEMON_NOT_RUNNING")
        .output()
        .unwrap();
    assert_eq!(code(&out), 1);
    assert_eq!(
        check_status(&world.report(), "mirror_unsupported_honest"),
        "fail"
    );
    world.assert_healed();
}

#[test]
fn a_failed_restore_leaves_the_watchdog_armed() {
    let world = World::new();
    let out = world
        .unattended("quit-leaves-mirrored restore-fails")
        .output()
        .unwrap();
    assert_eq!(code(&out), 1);
    let report = world.report();
    assert_eq!(report["safety"]["recovery"], "failed");
    assert_eq!(report["safety"]["final_native_layout_ok"], false);
    let dir = world.rescue_dir();
    assert!(
        !dir.join("done").exists(),
        "no done marker after a failed restore"
    );
    wait_for("the watchdog", Duration::from_secs(10), || {
        dir.join("rescued").exists()
    });
}

#[test]
fn interrupting_a_mirrored_screen_restores_it() {
    for (name, sig) in [("SIGINT", Signal::INT), ("SIGHUP", Signal::HUP)] {
        let world = World::new();
        let mut child = world.unattended("").stdout(Stdio::null()).spawn().unwrap();
        wait_for("mirroring", Duration::from_secs(20), || {
            world.read("layout") == "mirrored\n"
        });
        signal(&child, sig);
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(1), "{name}");
        let report = world.report();
        assert_eq!(check_status(&report, "stage_interrupted"), "fail", "{name}");
        assert_eq!(report["safety"]["recovery"], "restored", "{name}");
        assert_eq!(report["safety"]["watchdog_acted"], false, "{name}");
        world.assert_healed();
    }
}

#[test]
fn a_panic_restores_the_layout_and_still_writes_the_report() {
    let world = World::new();
    let out = world
        .unattended("")
        .env("PERDEON_QA_TEST_PANIC_AT", "hold")
        .output()
        .unwrap();
    assert_eq!(code(&out), 1);
    let report = world.report();
    assert_eq!(check_status(&report, "internal_error"), "fail");
    assert_eq!(report["safety"]["recovery"], "restored");
    world.assert_healed();
}

#[test]
fn killing_the_harness_leaves_the_repair_to_the_detached_watchdog() {
    let world = World::new();
    // Its own process group stands in for a terminal window that is closed with everything in it.
    let mut child = world
        .unattended("")
        .stdout(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    wait_for("mirroring", Duration::from_secs(20), || {
        world.read("layout") == "mirrored\n"
    });
    let watch_pid = world.read("watch-pid");
    assert_eq!(
        world.read("watch-sid"),
        watch_pid,
        "the watchdog leads its own session"
    );
    signal(&child, Signal::KILL);
    child.wait().unwrap();
    let dir = world.rescue_dir();
    wait_for("the watchdog", Duration::from_secs(10), || {
        dir.join("rescued").exists()
    });
    assert_eq!(world.read("layout"), "extended\n");
    wait_for("the daemon to die", Duration::from_secs(5), || {
        world.daemon_is_dead()
    });
}

#[test]
fn a_wrong_path_is_a_usage_error() {
    let world = World::new();
    let out = world
        .harness("readonly", Path::new("/nonexistent/perdeon"))
        .output()
        .unwrap();
    assert_eq!(code(&out), 2);
    assert!(!world.path("report.json").exists());
}

// ---- Real perdeon, real rescue tool, private Xvfb -------------------------------------------------

struct Xvfb {
    server: Child,
    display: String,
}

impl Xvfb {
    /// `-displayfd` lets the server pick a free number, so no existing display is ever touched.
    fn start() -> Self {
        let mut server = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1280x720x24",
                "-nolisten",
                "tcp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut line = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        Self {
            server,
            display: format!(":{}", line.trim()),
        }
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn real_perdeon() -> PathBuf {
    let bin = std::env::var_os("PERDEON_QA_TEST_BIN").expect("PERDEON_QA_TEST_BIN is set");
    fs::canonicalize(bin).expect("the perdeon binary exists")
}

fn real_rescue() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/rescue/perdeon-rescue.sh")
}

#[test]
#[ignore = "needs Xvfb and PERDEON_QA_TEST_BIN"]
fn real_readonly_stage_passes_on_a_private_display() {
    let xvfb = Xvfb::start();
    let world = World::new();
    let config = world.path("home-of-tester/.config/perdeon/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "schema_version = 1\n").unwrap();
    let out = world
        .harness("readonly", &real_perdeon())
        .env("DISPLAY", &xvfb.display)
        .output()
        .unwrap();
    let report = world.report();
    assert_eq!(code(&out), 0, "{report:#}");
    assert_eq!(report["summary"]["skipped"], 0, "{report:#}");
    assert_eq!(report["safety"]["user_config_untouched"], true);
    let left: Vec<_> = fs::read_dir(world.path("home-of-tester"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(left.len(), 1, "nothing new in the home directory: {left:?}");
}

#[test]
#[ignore = "needs Xvfb and PERDEON_QA_TEST_BIN"]
fn real_layout_stage_passes_on_a_private_display() {
    let xvfb = Xvfb::start();
    let world = World::new();
    let out = world
        .harness("layout", &real_perdeon())
        .arg("--rescue")
        .arg(real_rescue())
        .args(["--yes-change-layout", "--non-interactive"])
        .env("DISPLAY", &xvfb.display)
        .output()
        .unwrap();
    let report = world.report();
    assert_eq!(code(&out), 0, "{report:#}");
    assert_eq!(check_status(&report, "native_layout_after_quit"), "pass");
    assert_eq!(check_status(&report, "rescue_native_layout"), "pass");
    assert_eq!(report["safety"]["final_native_layout_ok"], true);
}
