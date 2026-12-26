//! The real daemon on the display server of a real macOS or Windows machine.
//!
//! Ignored by default: a daemon on a machine with two monitors shows its poster. Run it on
//! disposable CI machines only.
#![cfg(any(target_os = "macos", target_os = "windows"))]

use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

fn perdeon(state: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perdeon"));
    cmd.env("PERDEON_STATE_DIR", state)
        .arg("--config")
        .arg(state.join("config.toml"))
        .stdin(Stdio::null());
    cmd
}

fn call(state: &Path, command: &str) -> Output {
    perdeon(state).arg(command).output().expect("run perdeon")
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Where a daemon that does not end is stuck.
fn stack_of(daemon: &Child) -> String {
    if cfg!(target_os = "macos") {
        let sample = Command::new("/usr/bin/sample")
            .args([&daemon.id().to_string(), "1", "-mayDie"])
            .output();
        return sample.map_or_else(
            |err| format!("no stack sample: {err}"),
            |out| String::from_utf8_lossy(&out.stdout).into_owned(),
        );
    }
    String::new()
}

/// A slow Intel Mac once accepted `quit` 170 ms after the start and then never ended.
#[test]
#[ignore = "starts a real daemon on this machine's displays"]
fn a_daemon_that_is_quit_right_after_its_start_ends() {
    for round in 1..=8 {
        let dir = TempDir::new().unwrap();
        let log_path = dir.path().join("daemon.log");
        let log = File::create(&log_path).unwrap();
        let mut daemon = perdeon(dir.path())
            .arg("daemon")
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("start the daemon");

        let accepted = wait_for(Duration::from_secs(30), || {
            call(dir.path(), "quit").status.success()
        });
        let asked = Instant::now();
        let ended = wait_for(Duration::from_secs(10), || {
            daemon.try_wait().unwrap().is_some()
        });
        let log = || std::fs::read_to_string(&log_path).unwrap_or_default();
        if !ended {
            let stack = stack_of(&daemon);
            let _ = daemon.kill();
            let _ = daemon.wait();
            panic!(
                "round {round}: quit accepted: {accepted}, still running:\n{}\n{stack}",
                log()
            );
        }
        let status = daemon.wait().unwrap();
        assert!(accepted, "round {round}: ended by itself: {}", log());
        assert!(status.success(), "round {round}: {status}: {}", log());
        assert!(
            !log().contains("main loop did not end"),
            "round {round}: only the hard exit ended it: {}",
            log()
        );
        println!("round {round}: ended {:?} after quit", asked.elapsed());
    }
}
