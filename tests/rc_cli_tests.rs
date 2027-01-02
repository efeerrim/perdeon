//! Process isolation, IPC time limits, error reporting and uninstall.
//!
//! The tests marked `ignored` start real daemons on a private Xvfb and a private session bus:
//! `cargo test --test rc_cli_tests -- --ignored`. Set `PERDEON_TEST_INSTALLED_BIN` to an older
//! `perdeon` binary to give it the role of the installed daemon.

use std::process::{Command, Output, Stdio};
#[cfg(unix)]
use std::time::{Duration, Instant};

use perdeon::core::control::ErrorCode;
use perdeon::ipc::{start_ipc_server, DaemonCommand, IpcClient};
use perdeon::mcp::{handle_mcp_request, McpContext};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::sync::{broadcast, mpsc};

mod common;

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_perdeon")
}

/// A client that can only reach `endpoint`, never the desktop session running the tests.
fn client(dir: &TempDir, endpoint: &str) -> Command {
    let mut cmd = Command::new(bin_path());
    cmd.env("PERDEON_IPC_ENDPOINT", endpoint)
        .env("PERDEON_STATE_DIR", dir.path())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    cmd
}

fn json_of(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "no JSON answer: {err}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

/// Serves `endpoint` with a stand-in for the daemon loop that refuses every change.
async fn refusing_daemon(
    endpoint: &str,
    mirroring: &'static str,
) -> (perdeon::ipc::IpcServerHandle, mpsc::Receiver<&'static str>) {
    let (cmd_tx, mut cmd_rx) = mpsc::channel(16);
    let (event_tx, _) = broadcast::channel(4);
    let (seen_tx, seen_rx) = mpsc::channel(16);
    let handle = start_ipc_server(Some(endpoint.to_string()), cmd_tx, event_tx)
        .await
        .unwrap();
    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            let refused = || Err("no common mode".to_string());
            let name = match cmd {
                DaemonCommand::SetMode { reply, .. } => {
                    let _ = reply.send(refused());
                    "set_mode"
                }
                DaemonCommand::Toggle { reply } => {
                    let _ = reply.send(Err("no common mode".to_string()));
                    "toggle"
                }
                DaemonCommand::Reload { reply } => {
                    let _ = reply.send(Err("no common mode".to_string()));
                    "reload"
                }
                DaemonCommand::SessionStarted { reply } => {
                    let _ = reply.send(refused());
                    "session_start"
                }
                DaemonCommand::GetStatus { reply } => {
                    let _ = reply.send(Err("no common mode".to_string()));
                    "get_status"
                }
                DaemonCommand::GetCapabilities { reply } => {
                    let _ = reply.send(Ok(json!({ "mirroring": { "state": mirroring } })));
                    continue;
                }
                _ => "other",
            };
            let _ = seen_tx.send(name).await;
        }
    });
    (handle, seen_rx)
}

async fn run(mut cmd: Command) -> Output {
    tokio::task::spawn_blocking(move || cmd.output().unwrap())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn daemon_errors_reach_the_user_once_and_with_their_own_code() {
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "errors");
    let (server, mut seen) = refusing_daemon(&endpoint, "supported").await;

    for (args, method, code, exit) in [
        (
            &["mode", "mirror"][..],
            "set_mode",
            "DISPLAY_BACKEND_ERROR",
            5,
        ),
        (&["toggle"], "toggle", "DISPLAY_BACKEND_ERROR", 5),
        (&["reload"], "reload", "CONFIG_VALIDATION_ERROR", 3),
        (&["session", "start"], "session_start", "INTERNAL_ERROR", 1),
        (&["status"], "get_status", "INTERNAL_ERROR", 1),
    ] {
        let mut cmd = client(&dir, &endpoint);
        cmd.arg("--json").args(args);
        let out = run(cmd).await;
        let answer = json_of(&out);
        assert_eq!(answer["error"]["code"], code, "{args:?}: {answer}");
        assert_eq!(answer["error"]["message"], "no common mode", "{args:?}");
        assert_eq!(out.status.code(), Some(exit), "{args:?}");
        assert_eq!(seen.recv().await, Some(method), "{args:?}");
        assert!(seen.try_recv().is_err(), "{args:?} ran more than once");
    }
    server.shutdown();
}

/// The daemon can take over a config while the screens cannot follow it. Every client says so, and
/// none calls it a refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reload_with_a_display_problem_is_done_but_not_silent() {
    const PROBLEM: &str = "DP-9 is not connected";
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "warning");
    let (cmd_tx, mut cmd_rx) = mpsc::channel(16);
    let (event_tx, _) = broadcast::channel(4);
    let server = start_ipc_server(Some(endpoint.clone()), cmd_tx, event_tx)
        .await
        .unwrap();
    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            if let DaemonCommand::Reload { reply } = cmd {
                let _ = reply.send(Ok(Some(PROBLEM.to_string())));
            }
        }
    });

    let mut cmd = client(&dir, &endpoint);
    cmd.args(["--json", "pointer", "set", "disabled"]);
    let out = run(cmd).await;
    let answer = json_of(&out);
    assert_eq!(out.status.code(), Some(0), "{answer}");
    assert_eq!(answer["data"]["daemon_reloaded"], true, "{answer}");
    assert_eq!(answer["data"]["reload_error"], Value::Null, "{answer}");
    assert_eq!(answer["data"]["reload_warning"], PROBLEM, "{answer}");

    let mut cmd = client(&dir, &endpoint);
    cmd.args(["--json", "reload"]);
    let answer = json_of(&run(cmd).await);
    assert_eq!(answer["data"]["reloaded"], true, "{answer}");
    assert_eq!(answer["data"]["warning"], PROBLEM, "{answer}");

    let mut cmd = client(&dir, &endpoint);
    cmd.args(["pointer", "set", "block_poster_outputs"]);
    let text = String::from_utf8(run(cmd).await.stdout).unwrap();
    assert!(
        text.contains("in effect") && text.contains(PROBLEM),
        "{text}"
    );

    let ctx = McpContext::new(dir.path().join("config.toml"), Some(endpoint));
    let answer = handle_mcp_request(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "apply_config",
            "arguments": { "patch": { "mirror": { "grace_ms": 1234 } } },
        }}),
        &ctx,
    )
    .await
    .unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let result: Value = serde_json::from_str(text).unwrap();
    assert_eq!(result["daemon_reloaded"], true, "{result}");
    assert_eq!(result["reload_error"], Value::Null, "{result}");
    assert_eq!(result["reload_warning"], PROBLEM, "{result}");
    server.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mirroring_a_session_cannot_do_is_an_unsupported_capability() {
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "unsupported");
    let (server, _seen) = refusing_daemon(&endpoint, "unsupported").await;

    let mut cmd = client(&dir, &endpoint);
    cmd.args(["--json", "mode", "mirror"]);
    let out = run(cmd).await;
    assert_eq!(json_of(&out)["error"]["code"], "UNSUPPORTED_CAPABILITY");
    assert_eq!(out.status.code(), Some(6));

    // The other direction does not need mirroring, so its failure is a real one.
    let mut cmd = client(&dir, &endpoint);
    cmd.args(["--json", "mode", "poster"]);
    let out = run(cmd).await;
    assert_eq!(json_of(&out)["error"]["code"], "DISPLAY_BACKEND_ERROR");
    server.shutdown();
}

#[tokio::test]
async fn a_live_endpoint_is_never_taken_over() {
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "live");
    let (first, _seen) = refusing_daemon(&endpoint, "supported").await;

    let (cmd_tx, _cmd_rx) = mpsc::channel(4);
    let (event_tx, _) = broadcast::channel(4);
    assert!(
        start_ipc_server(Some(endpoint.clone()), cmd_tx, event_tx)
            .await
            .is_err(),
        "a second server took over a live endpoint"
    );

    // The answer is a refusal, but it comes from the first daemon, over its own endpoint.
    let answer = IpcClient::new(endpoint).call("get_status", json!({})).await;
    assert_eq!(answer.unwrap_err().message, "no common mode");
    first.shutdown();
}

#[cfg(unix)]
#[tokio::test]
async fn only_our_own_or_a_dead_socket_is_removed() {
    use std::os::unix::net::UnixListener;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("p.sock");
    let endpoint = path.display().to_string();

    // Left behind by a crash: replaced.
    drop(UnixListener::bind(&path).unwrap());
    // A child another test forks at this moment holds the listener until its exec.
    let wait_for_children = || {
        while std::os::unix::net::UnixStream::connect(&path).is_ok() {
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for_children();
    let (server, _seen) = refusing_daemon(&endpoint, "supported").await;

    // Meanwhile bound by somebody else: kept when we stop.
    std::fs::remove_file(&path).unwrap();
    let other = UnixListener::bind(&path).unwrap();
    server.shutdown();
    assert!(path.exists(), "shutdown removed a socket it did not create");
    drop(other);
    wait_for_children();

    let (server, _seen) = refusing_daemon(&endpoint, "supported").await;
    server.shutdown();
    assert!(!path.exists(), "our own socket stayed behind");

    // A wrong --ipc path must not cost the user a file.
    std::fs::write(&path, "notes").unwrap();
    let (cmd_tx, _cmd_rx) = mpsc::channel(4);
    let (event_tx, _) = broadcast::channel(4);
    assert!(start_ipc_server(Some(endpoint), cmd_tx, event_tx)
        .await
        .is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "notes");
}

#[cfg(unix)]
#[test]
fn clients_give_up_on_a_daemon_that_does_not_answer() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("stuck.sock");
    // Connections queue up here and nobody accepts them, as with a stopped process.
    let _stuck = std::os::unix::net::UnixListener::bind(&path).unwrap();

    let started = Instant::now();
    let children = ["status", "quit", "diagnose"].map(|command| {
        let child = client(&dir, path.to_str().unwrap())
            .args(["--json", command])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        (command, child)
    });
    for (command, child) in children {
        let out = child.wait_with_output().unwrap();
        let answer = json_of(&out);
        if command == "diagnose" {
            let text = answer.to_string();
            assert!(text.contains("not responding"), "{text}");
            continue;
        }
        assert_eq!(answer["error"]["code"], "INTERNAL_ERROR", "{command}");
        assert_eq!(out.status.code(), Some(1), "{command}");
        let message = answer["error"]["message"].as_str().unwrap();
        assert!(message.contains("not responding"), "{message}");
        let hint = answer["error"]["hint"].as_str().unwrap();
        assert!(hint.contains("start `perdeon daemon` again"), "{hint}");
        assert!(
            !hint.contains("systemctl"),
            "an isolated client points at the installed service: {hint}"
        );
        #[cfg(target_os = "linux")]
        assert!(hint.contains(&std::process::id().to_string()), "{hint}");
    }
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn state_dir_alone_gives_a_separate_endpoint() {
    let dir = TempDir::new().unwrap();
    let endpoint = |state: &str| {
        let out = client(&dir, "")
            .env("PERDEON_STATE_DIR", dir.path().join(state))
            .env("XDG_RUNTIME_DIR", dir.path())
            .args(["--json", "diagnose"])
            .output()
            .unwrap();
        json_of(&out)["data"]["ipc_endpoint"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (a, b) = (endpoint("a"), endpoint("b"));
    assert_ne!(a, b);
    #[cfg(unix)]
    assert_eq!(
        a,
        dir.path().join("a").join("perdeon.sock").to_str().unwrap()
    );
}

#[test]
fn a_closed_output_pipe_ends_quietly_and_keeps_the_exit_code() {
    let dir = TempDir::new().unwrap();
    let absent = common::ipc_endpoint(&dir, "absent");
    for (args, exit) in [
        (&["--json", "capabilities"][..], 0),
        (&["config", "schema"], 0),
        (
            &["--json", "status"],
            ErrorCode::DaemonNotRunning.exit_code(),
        ),
    ] {
        let mut child = client(&dir, &absent)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
        assert_eq!(out.status.code(), Some(exit), "{args:?}: {stderr}");
    }
}

/// The change is on disk, but the running daemon keeps its old settings: a script and a user have to
/// learn that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_the_running_daemon_refuses_is_not_a_success() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        "[poster]\nfit = \"zoom\"\n[profiles.film]\nfit = \"stretch\"\n",
    )
    .unwrap();
    let endpoint = common::ipc_endpoint(&dir, "refuses");
    let (server, _seen) = refusing_daemon(&endpoint, "supported").await;
    let perdeon = |json: bool, args: &[&str]| {
        let mut cmd = client(&dir, &endpoint);
        cmd.env("LC_ALL", "C").arg("--config").arg(&config);
        if json {
            cmd.arg("--json");
        }
        cmd.args(args);
        run(cmd)
    };

    let commands: [&[&str]; 8] = [
        &["poster", "set", "--background", "/nope/typo.png"],
        &["pointer", "set", "primary_only"],
        &["trigger", "add", "vlc"],
        &["trigger", "remove", "vlc"],
        &["trigger", "policy", "--grace-ms", "1234"],
        &["profile", "apply", "film"],
        &["config", "apply", "--patch-json", r#"{"grace_ms":4321}"#],
        &["config", "rollback"],
    ];
    for args in commands {
        let before = std::fs::read_to_string(&config).unwrap();
        let out = perdeon(true, args).await;
        assert_eq!(out.status.code(), Some(3), "{args:?}: {out:?}");
        assert_ne!(std::fs::read_to_string(&config).unwrap(), before);
        let answer = json_of(&out);
        assert_eq!(answer["ok"], false, "{args:?}");
        assert_eq!(answer["error"]["code"], "CONFIG_VALIDATION_ERROR");
        let data = &answer["data"];
        assert_eq!(data["daemon_reloaded"], false, "{args:?}");
        assert_eq!(data["reload_error"], "no common mode", "{args:?}");
        if args == ["config", "rollback"] {
            assert_eq!(data["rolled_back"], true);
            let kept = data["replaced_config_path"].as_str().unwrap();
            assert_eq!(std::fs::read_to_string(kept).unwrap(), before);
        } else {
            assert_ne!(data["report"]["changes"], json!([]), "{args:?}");
        }
    }

    let out = perdeon(false, commands[0]).await;
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stdout.contains("Warning:"), "{stdout}");
    assert!(stdout.contains("/nope/typo.png"), "{stdout}");
    assert!(!stdout.contains("reloaded"), "{stdout}");
    assert!(stderr.contains("saved, but the running daemon"), "{stderr}");
    assert!(stderr.contains("no common mode"), "{stderr}");

    // Not asked to reload, or nobody there to reload: the change alone is the success.
    let quiet = perdeon(true, &["trigger", "add", "mpv", "--reload", "false"]).await;
    assert_eq!(quiet.status.code(), Some(0), "{quiet:?}");
    server.shutdown();
    let stopped = perdeon(true, &["trigger", "add", "obs"]).await;
    assert_eq!(stopped.status.code(), Some(0), "{stopped:?}");
    assert_eq!(json_of(&stopped)["data"]["reload_error"], json!(null));
}

/// Answers `quit` like a daemon whose process ends `lifetime` later.
#[cfg(unix)]
#[test]
fn quit_waits_until_the_daemon_has_gone() {
    use std::io::{BufRead, BufReader, Write};
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "slow");
    let listener = std::os::unix::net::UnixListener::bind(&endpoint).unwrap();
    let lifetime = Duration::from_millis(1500);
    let daemon = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["method"], "quit");
        let answer = json!({
            "api_version": "1.0", "id": request["id"], "ok": true, "result": { "quitting": true }
        });
        (&stream)
            .write_all(format!("{answer}\n").as_bytes())
            .unwrap();
        std::thread::sleep(lifetime);
    });
    let started = Instant::now();
    let out = client(&dir, &endpoint).arg("quit").output().unwrap();
    assert!(started.elapsed() >= lifetime, "{:?}", started.elapsed());
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("stopped"));
    daemon.join().unwrap();
}

#[cfg(target_os = "linux")]
mod uninstall {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A home directory with an installed Perdeon, and a `systemctl` that writes down its calls.
    struct Home {
        dir: TempDir,
    }

    impl Home {
        fn new(disable_works: bool) -> Self {
            let home = Self {
                dir: TempDir::new().unwrap(),
            };
            for file in [
                ".config/systemd/user/perdeon.service",
                ".config/perdeon/config.toml",
                ".local/bin/perdeon",
            ] {
                let path = home.path(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "x").unwrap();
            }
            let script = home.path("bin/systemctl");
            std::fs::create_dir_all(script.parent().unwrap()).unwrap();
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\necho \"$*\" >> '{}'\ncase $2 in\n  show) echo \"FragmentPath=$UNIT\" ;;\n  disable) {} ;;\nesac\n",
                    home.path("calls").display(),
                    if disable_works {
                        ":"
                    } else {
                        "echo 'stop timed out' >&2; exit 1"
                    }
                ),
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            home
        }

        fn path(&self, relative: &str) -> std::path::PathBuf {
            self.dir.path().join(relative)
        }

        fn unit(&self) -> std::path::PathBuf {
            self.path(".config/systemd/user/perdeon.service")
        }

        /// Runs `perdeon uninstall-user` while systemd has the unit loaded from `loaded`.
        fn uninstall(&self, loaded: &std::path::Path, extra: &[(&str, &str)]) -> Output {
            self.run(&["uninstall-user"], loaded, extra)
        }

        fn run(&self, args: &[&str], loaded: &std::path::Path, extra: &[(&str, &str)]) -> Output {
            let mut cmd = Command::new(bin_path());
            cmd.env_clear()
                .env("HOME", self.dir.path())
                .env("XDG_RUNTIME_DIR", self.dir.path())
                .env(
                    "PATH",
                    format!("{}:/usr/bin:/bin", self.path("bin").display()),
                )
                .env("UNIT", loaded)
                .arg("--json")
                .args(args);
            for (name, value) in extra {
                cmd.env(name, value);
            }
            cmd.output().unwrap()
        }

        /// Path and content of every file, without the log of the stand-in for `systemctl`.
        fn files(&self) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
            let mut files = std::collections::BTreeMap::new();
            let mut dirs = vec![self.dir.path().to_path_buf()];
            while let Some(dir) = dirs.pop() {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        dirs.push(path);
                    } else if path != self.path("calls") {
                        let content = std::fs::read(&path).unwrap();
                        files.insert(path, content);
                    }
                }
            }
            files
        }

        fn calls(&self) -> String {
            std::fs::read_to_string(self.path("calls")).unwrap_or_default()
        }
    }

    #[test]
    fn stops_the_installed_unit_and_keeps_configuration_and_program() {
        let home = Home::new(true);
        let out = home.uninstall(&home.unit(), &[]);
        assert!(out.status.success(), "{out:?}");
        assert!(home
            .calls()
            .contains("--user disable --now perdeon.service"));
        assert!(!home.unit().exists());
        assert!(home.path(".config/perdeon/config.toml").exists());
        assert!(home.path(".local/bin/perdeon").exists());
        let report = json_of(&out).to_string();
        assert!(report.contains(".local/bin/perdeon"), "{report}");
    }

    #[test]
    fn leaves_a_unit_from_another_place_running() {
        let home = Home::new(true);
        let other = Home::new(true);
        let wants = home.path(".config/systemd/user/graphical-session.target.wants");
        std::fs::create_dir_all(&wants).unwrap();
        std::os::unix::fs::symlink(home.unit(), wants.join("perdeon.service")).unwrap();

        let out = home.uninstall(&other.unit(), &[]);
        assert!(out.status.success(), "{out:?}");
        assert!(!home.calls().contains("disable"), "{}", home.calls());
        assert!(!home.unit().exists());
        assert!(wants.join("perdeon.service").symlink_metadata().is_err());
        assert!(other.unit().exists());
    }

    #[test]
    fn removes_nothing_when_the_daemon_cannot_be_stopped() {
        let home = Home::new(false);
        let out = home.uninstall(&home.unit(), &[]);
        assert!(!out.status.success());
        let message = json_of(&out)["error"]["message"].to_string();
        assert!(message.contains("stop timed out"), "{message}");
        assert!(home.unit().exists());
    }

    #[test]
    fn an_isolated_instance_does_not_stop_the_installed_unit() {
        let home = Home::new(true);
        let out = home.uninstall(&home.unit(), &[("PERDEON_STATE_DIR", "/nonexistent")]);
        assert!(!out.status.success());
        assert!(!home.calls().contains("disable"), "{}", home.calls());
        assert!(home.unit().exists());
    }

    /// Not even while systemd does not run the unit, or cannot be reached.
    #[test]
    fn an_isolated_instance_does_not_touch_the_installed_files() {
        let home = Home::new(true);
        let before = home.files();
        let elsewhere = std::path::Path::new("/nonexistent/perdeon.service");
        for isolation in [
            ("PERDEON_STATE_DIR", "/nonexistent"),
            ("PERDEON_IPC_ENDPOINT", "/nonexistent/perdeon.sock"),
        ] {
            for command in ["install-user", "uninstall-user"] {
                let out = home.run(&[command], elsewhere, &[isolation]);
                assert!(!out.status.success(), "{command}: {out:?}");
                let error = json_of(&out)["error"]["message"].to_string();
                assert!(error.contains("PERDEON_STATE_DIR"), "{error}");
                assert_eq!(home.files(), before, "{command} with {isolation:?}");

                // Looking at the plan is harmless, whether the unit is loaded or not.
                for loaded in [elsewhere, &home.unit()] {
                    let plan = home.run(&[command, "--dry-run"], loaded, &[isolation]);
                    assert!(plan.status.success(), "{command}: {plan:?}");
                    assert_eq!(home.files(), before, "{command} --dry-run");
                }
            }
        }
        assert!(!home.calls().contains("disable"), "{}", home.calls());
    }
}

#[cfg(target_os = "linux")]
mod desktop_session {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::path::{Path, PathBuf};
    use std::process::Child;

    struct ChildGuard(Child);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Starts a server that prints its address as its first line.
    fn start_server(program: &str, args: &[&str]) -> (ChildGuard, String) {
        let mut server = ChildGuard(
            Command::new(program)
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap_or_else(|err| panic!("{program} is needed for this test: {err}")),
        );
        let mut line = String::new();
        BufReader::new(server.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(!line.trim().is_empty(), "{program} did not start");
        (server, line.trim().to_string())
    }

    /// A private X server and session bus with one user's directories.
    struct Session {
        dir: TempDir,
        display: String,
        bus: String,
        _servers: [ChildGuard; 2],
    }

    impl Session {
        fn start() -> Self {
            let dir = TempDir::new().unwrap();
            let (xvfb, number) = start_server(
                "Xvfb",
                &[
                    "-displayfd",
                    "1",
                    "-screen",
                    "0",
                    "1280x720x24",
                    "-nolisten",
                    "tcp",
                ],
            );
            let (bus, address) = start_server(
                "dbus-daemon",
                &["--session", "--nofork", "--nopidfile", "--print-address=1"],
            );
            std::fs::create_dir_all(dir.path().join("run")).unwrap();
            Self {
                dir,
                display: format!(":{number}"),
                bus: address,
                _servers: [xvfb, bus],
            }
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.dir.path().join(relative)
        }

        /// A command in this session as the installed Perdeon sees it, without any override.
        fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
            let mut cmd = Command::new(program);
            cmd.env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", self.dir.path())
                .env("XDG_RUNTIME_DIR", self.path("run"))
                .env("DBUS_SESSION_BUS_ADDRESS", &self.bus)
                .env("DISPLAY", &self.display);
            cmd
        }

        fn status(&self) -> Value {
            let out = self
                .command(bin_path())
                .args(["--json", "status"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            json_of(&out)["data"].clone()
        }

        fn bus_name_owner(&self) -> String {
            let out = self
                .command("dbus-send")
                .args([
                    "--session",
                    "--print-reply=literal",
                    "--dest=org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus.GetNameOwner",
                    "string:tr.perdeon.PerDeon",
                ])
                .output()
                .unwrap();
            assert!(out.status.success(), "nobody owns the name: {out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        fn start_daemon(&self, mut cmd: Command, log: &str) -> ChildGuard {
            let log = std::fs::File::create(self.path(log)).unwrap();
            let config = self.path("config.toml");
            if !config.exists() {
                // 0.2.0 does not start without a background picture.
                let picture = self.path("background.png");
                image::RgbaImage::from_pixel(64, 64, image::Rgba([20, 20, 30, 255]))
                    .save(&picture)
                    .unwrap();
                std::fs::write(
                    &config,
                    format!("[poster]\nbackground = \"{}\"\n", picture.display()),
                )
                .unwrap();
            }
            ChildGuard(
                cmd.arg("daemon")
                    .arg("--config")
                    .arg(config)
                    .stdout(Stdio::null())
                    .stderr(log)
                    .spawn()
                    .unwrap(),
            )
        }
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "no {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `quit` has just returned: the next daemon could start, and the old process is on its way out.
    fn assert_ended(session: &Session, daemon: &mut ChildGuard) {
        use fs4::fs_std::FileExt;
        // 0.2.0 has no instance lock.
        if let Ok(lock) = std::fs::File::open(session.path("run/perdeon.lock")) {
            lock.try_lock_exclusive()
                .expect("`quit` came back while the daemon was still running");
            FileExt::unlock(&lock).unwrap();
        }
        wait_until("end of the daemon", || {
            daemon.0.try_wait().unwrap().is_some()
        });
    }

    fn inode(path: &Path) -> Option<u64> {
        use std::os::unix::fs::MetadataExt;
        path.symlink_metadata().ok().map(|meta| meta.ino())
    }

    const CLIENT_COMMANDS: &[&[&str]] = &[
        &["status"],
        &["mode", "poster"],
        &["mode", "mirror"],
        &["mode", "auto"],
        &["toggle"],
        &["confirm"],
        &["session", "start"],
        &["session", "end"],
        &["reload"],
        &["diagnose"],
        &["displays"],
        &["capabilities"],
        &["quit"],
    ];

    #[test]
    #[ignore = "needs Xvfb and dbus-daemon"]
    fn an_isolated_perdeon_never_disturbs_the_installed_one() {
        let session = Session::start();
        let installed_bin =
            std::env::var_os("PERDEON_TEST_INSTALLED_BIN").unwrap_or_else(|| bin_path().into());
        let mut installed = session.start_daemon(session.command(installed_bin), "installed.log");
        wait_until("installed daemon", || {
            session
                .command(bin_path())
                .args(["--json", "status"])
                .output()
                .unwrap()
                .status
                .success()
        });

        let socket = session.path("run/perdeon.sock");
        let before = session.status();
        assert_eq!(before["auto"], true);
        let owner = session.bus_name_owner();
        let socket_before = inode(&socket);
        let mut check = |after: &str| {
            assert!(
                installed.0.try_wait().unwrap().is_none(),
                "installed daemon ended after {after}"
            );
            assert_eq!(session.bus_name_owner(), owner, "bus name after {after}");
            assert_eq!(inode(&socket), socket_before, "socket after {after}");
            let now = session.status();
            for field in ["mode", "auto"] {
                assert_eq!(now[field], before[field], "{field} after {after}");
            }
        };

        // Clients whose own daemon does not run, isolated by either variable.
        let state = session.path("isolated");
        let absent = session.path("run/absent.sock");
        for (name, value) in [
            ("PERDEON_STATE_DIR", &state),
            ("PERDEON_IPC_ENDPOINT", &absent),
        ] {
            for args in CLIENT_COMMANDS {
                let out = session
                    .command(bin_path())
                    .env(name, value)
                    .arg("--json")
                    .args(*args)
                    .output()
                    .unwrap();
                if !matches!(args[0], "diagnose" | "displays" | "capabilities") {
                    assert_eq!(
                        json_of(&out)["error"]["code"],
                        "DAEMON_NOT_RUNNING",
                        "{args:?} with {name}"
                    );
                }
                check(&format!("{args:?} with {name}"));
            }
        }

        // A second daemon that is isolated by its state directory only.
        let isolated = || {
            let mut cmd = session.command(bin_path());
            cmd.env("PERDEON_STATE_DIR", &state);
            cmd
        };
        let mut second = session.start_daemon(isolated(), "isolated.log");
        wait_until("isolated daemon", || {
            isolated().arg("status").output().unwrap().status.success()
        });
        check("start of the isolated daemon");
        for args in CLIENT_COMMANDS {
            let out = isolated().arg("--json").args(*args).output().unwrap();
            if matches!(args, ["mode", "poster"]) {
                assert!(out.status.success(), "{out:?}");
                let status = isolated().args(["--json", "status"]).output().unwrap();
                assert_eq!(json_of(&status)["data"]["auto"], false);
            }
            check(&format!("{args:?} on the isolated daemon"));
        }
        wait_until("end of the isolated daemon", || {
            second.0.try_wait().unwrap().is_some()
        });
        check("end of the isolated daemon");

        // Its own state directory, but the endpoint of the installed daemon by mistake.
        if socket_before.is_some() {
            let out = isolated()
                .args(["--json", "daemon", "--ipc"])
                .arg(&socket)
                .output()
                .unwrap();
            assert_eq!(json_of(&out)["error"]["code"], "CONFLICT", "{out:?}");
            check("a refused daemon");
        }

        // The installed one still obeys its own clients.
        let quit = session.command(bin_path()).arg("quit").output().unwrap();
        assert!(quit.status.success(), "{quit:?}");
        assert_ended(&session, &mut installed);
        assert!(!socket.exists());
    }

    /// The daemon comes up without its picture and cleans up after a crash in mirror mode.
    #[test]
    #[ignore = "needs Xvfb and dbus-daemon"]
    fn a_missing_picture_does_not_stop_crash_recovery() {
        let session = Session::start();
        let perdeon = |args: &[&str]| {
            session
                .command(bin_path())
                .arg("--config")
                .arg(session.path("config.toml"))
                .args(args)
                .output()
                .unwrap()
        };
        let ready = || perdeon(&["status"]).status.success();
        // This test edits the crash state and starts the replacement itself. A watchdog
        // taking over in between would own the lock before the second process starts.
        let mut command = session.command(bin_path());
        command.env("PERDEON_EXTERNAL_SUPERVISOR", "1");
        let mut first = session.start_daemon(command, "first.log");
        wait_until("first daemon", ready);
        let state = session.path(".local/state/perdeon/state.json");
        wait_until("state file", || state.exists());
        first.0.kill().unwrap();
        first.0.wait().unwrap();

        let mut crashed: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        crashed["effective_mode"] = json!("mirror");
        std::fs::write(&state, crashed.to_string()).unwrap();
        let picture = session.path("background.png");
        std::fs::rename(&picture, session.path("unplugged.png")).unwrap();

        let mut second = session.start_daemon(session.command(bin_path()), "second.log");
        wait_until("second daemon", ready);
        let now: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        assert_eq!(now["effective_mode"], "poster");
        let status = perdeon(&["status"]);
        let status = String::from_utf8_lossy(&status.stdout);
        assert!(
            status.contains("background.png (file not found)"),
            "{status}"
        );
        let doctor = perdeon(&["diagnose"]);
        let doctor = String::from_utf8_lossy(&doctor.stdout);
        assert!(doctor.contains("[WARN] config:"), "{doctor}");

        let log = std::fs::read_to_string(session.path("second.log")).unwrap();
        assert!(log.contains("background.png"), "{log}");

        assert!(perdeon(&["reload"]).status.success());
        std::fs::rename(session.path("unplugged.png"), &picture).unwrap();
        assert!(perdeon(&["reload"]).status.success());

        // `quit` returns when the next daemon can start.
        for _ in 0..5 {
            assert!(perdeon(&["quit"]).status.success());
            assert_ended(&session, &mut second);
            second = session.start_daemon(session.command(bin_path()), "next.log");
            wait_until("next daemon", ready);
        }
    }

    /// The settings of the running daemon, not those in the file.
    fn configured_policy(session: &Session) -> Value {
        session.status()["jail"]["policy"].clone()
    }

    fn change(session: &Session, args: &[&str]) -> (Option<i32>, Value) {
        let out = session
            .command(bin_path())
            .args(["--json", "--config"])
            .arg(session.path("config.toml"))
            .args(args)
            .output()
            .unwrap();
        (out.status.code(), json_of(&out))
    }

    /// A laptop away from the monitor that its config names as the main one: the daemon takes every
    /// change over but cannot show a poster.
    #[test]
    #[ignore = "needs Xvfb and dbus-daemon"]
    fn a_change_that_is_in_effect_is_not_called_refused() {
        let session = Session::start();
        let config = session.path("config.toml");
        std::fs::write(&config, "[general]\nprimary = \"DP-9\"\n").unwrap();
        let _daemon = session.start_daemon(session.command(bin_path()), "daemon.log");
        wait_until("daemon", || {
            let probe = session.command(bin_path()).arg("status").output().unwrap();
            probe.status.success()
        });
        assert_eq!(configured_policy(&session), "block_poster_outputs");

        let (code, answer) = change(&session, &["pointer", "set", "disabled"]);
        assert_eq!(configured_policy(&session), "disabled");
        assert_eq!(code, Some(0), "{answer}");
        assert_eq!(answer["data"]["daemon_reloaded"], true, "{answer}");
        assert_eq!(answer["data"]["reload_error"], json!(null));
        let warning = answer["data"]["reload_warning"].as_str().unwrap();
        assert!(warning.contains("DP-9"), "{warning}");

        let (code, answer) = change(&session, &["reload"]);
        assert_eq!(code, Some(0), "{answer}");
        assert!(answer["data"]["warning"].is_string(), "{answer}");

        // Only a config that was refused leaves the old settings in effect.
        std::fs::write(&config, "[general]\npointer_policy = \"nonsense\"\n").unwrap();
        let (code, answer) = change(&session, &["reload"]);
        assert_eq!(code, Some(3), "{answer}");
        let hint = answer["error"]["hint"].as_str().unwrap();
        assert!(hint.contains("keeps its previous settings"), "{hint}");
        assert_eq!(configured_policy(&session), "disabled");
    }

    /// The disk with the poster is not plugged in. That is no reason to refuse other changes, but a
    /// change that names a missing picture itself is one.
    #[test]
    #[ignore = "needs Xvfb and dbus-daemon"]
    fn a_picture_that_was_already_missing_does_not_block_other_changes() {
        let session = Session::start();
        let config = session.path("config.toml");
        std::fs::write(&config, "[poster]\nbackground = \"/nope/usb.png\"\n").unwrap();
        let mut daemon = session.start_daemon(session.command(bin_path()), "daemon.log");
        wait_until("daemon", || {
            let probe = session.command(bin_path()).arg("status").output().unwrap();
            probe.status.success()
        });

        let (code, answer) = change(&session, &["pointer", "set", "disabled"]);
        assert_eq!(code, Some(0), "{answer}");
        assert_eq!(configured_policy(&session), "disabled");

        let (code, answer) = change(&session, &["poster", "set", "--logo", "/nope/logo.png"]);
        assert_eq!(code, Some(3), "{answer}");
        assert!(answer["data"]["reload_error"]
            .as_str()
            .unwrap()
            .contains("/nope/logo.png"));
        assert_eq!(session.status()["poster_files"]["logo"], json!(null));
        let (code, answer) = change(&session, &["config", "rollback"]);
        assert_eq!(code, Some(0), "{answer}");

        // The same rules for the signal.
        std::fs::write(
            &config,
            "[general]\npointer_policy = \"primary_only\"\n[poster]\nbackground = \"/nope/usb.png\"\n",
        )
        .unwrap();
        let pid = daemon.0.id().to_string();
        let sent = Command::new("kill").args(["-HUP", &pid]).status().unwrap();
        assert!(sent.success());
        wait_until("reload after SIGHUP", || {
            configured_policy(&session) == "primary_only"
        });
        assert!(daemon.0.try_wait().unwrap().is_none());
    }

    /// Every look at `slow.png` hangs as long as the file `server-is-gone` exists, as on a dead
    /// network mount.
    fn dead_server(session: &Session) -> impl Fn(&str) -> Command + '_ {
        let source = session.path("slow.c");
        std::fs::write(
            &source,
            r#"#define _GNU_SOURCE
#include <dlfcn.h>
#include <string.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
int statx(int dir, const char *path, int flags, unsigned mask, struct statx *out) {
    static int (*real)(int, const char *, int, unsigned, struct statx *);
    if (!real) real = dlsym(RTLD_NEXT, "statx");
    while (path && strstr(path, "slow.png") && !access(getenv("GONE"), F_OK)) usleep(20000);
    return real(dir, path, flags, mask, out);
}
"#,
        )
        .unwrap();
        let shim = session.path("slow.so");
        let built = Command::new("cc")
            .args(["-shared", "-fPIC", "-o"])
            .args([&shim, &source])
            .arg("-ldl")
            .status()
            .unwrap();
        assert!(built.success());
        std::fs::write(session.path("server-is-gone"), "").unwrap();
        move |program| {
            let mut cmd = session.command(program);
            cmd.env("LD_PRELOAD", &shim)
                .env("GONE", session.path("server-is-gone"));
            cmd
        }
    }

    #[test]
    #[ignore = "needs Xvfb, dbus-daemon and a C compiler"]
    fn a_picture_on_a_dead_server_does_not_hold_up_the_daemon() {
        let session = Session::start();
        let on_server = dead_server(&session);
        let config = session.path("config.toml");
        let picture = session.path("slow.png");
        image::RgbaImage::new(8, 8).save(&picture).unwrap();
        std::fs::write(
            &config,
            format!("[poster]\nbackground = \"{}\"\n", picture.display()),
        )
        .unwrap();

        // The server never answers, so whoever waits for it runs into the limits of `wait_until` and
        // of the clients.
        for by_signal in [false, true] {
            let mut daemon = session.start_daemon(on_server(bin_path()), "daemon.log");
            wait_until("daemon", || {
                let probe = session.command(bin_path()).arg("status").output();
                probe.unwrap().status.success()
            });
            let commands: [&[&str]; 5] = [
                &["mode", "poster"],
                &["pointer", "set", "primary_only"],
                &["pointer", "set", "disabled"],
                &["reload"],
                &["status"],
            ];
            for args in commands {
                let asked = Instant::now();
                let mut cmd = on_server(bin_path());
                let out = cmd
                    .arg("--config")
                    .arg(&config)
                    .args(args)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{args:?}: {out:?}");
                let took = asked.elapsed();
                assert!(took < Duration::from_secs(10), "{args:?} took {took:?}");
            }
            assert_eq!(configured_policy(&session), "disabled");

            if by_signal {
                let pid = daemon.0.id().to_string();
                let sent = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
                assert!(sent.success());
            } else {
                let quit = session.command(bin_path()).arg("quit").output().unwrap();
                assert!(quit.status.success(), "{quit:?}");
            }
            wait_until("end of the daemon", || {
                daemon.0.try_wait().unwrap().is_some()
            });
        }
    }

    /// With a session bus at hand, an error answered on the socket must not make the client try the
    /// same command again on the daemon that owns the bus name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs Xvfb and dbus-daemon"]
    async fn a_refused_command_is_not_repeated_over_the_session_bus() {
        let session = Session::start();
        let mut owner = session.start_daemon(session.command(bin_path()), "owner.log");
        wait_until("bus name", || {
            let out = session
                .command("dbus-send")
                .args([
                    "--session",
                    "--print-reply=literal",
                    "--dest=tr.perdeon.PerDeon",
                    "/tr/perdeon/PerDeon",
                    "tr.perdeon.PerDeon.GetStatus",
                ])
                .output()
                .unwrap();
            out.status.success()
        });

        // Same bus, another runtime directory: a socket whose daemon refuses everything.
        let run = session.path("run2");
        std::fs::create_dir_all(&run).unwrap();
        let command = |args: &[&str]| {
            let mut cmd = session.command(bin_path());
            cmd.env("XDG_RUNTIME_DIR", &run).arg("--json").args(args);
            cmd
        };
        let endpoint = run.join("perdeon.sock").display().to_string();
        let (server, _seen) = refusing_daemon(&endpoint, "supported").await;
        for args in [&["mode", "poster"][..], &["toggle"], &["session", "start"]] {
            let out = super::run(command(args)).await;
            let answer = json_of(&out);
            assert_eq!(answer["error"]["message"], "no common mode", "{args:?}");
        }
        server.shutdown();
        let untouched = session.status();
        assert_eq!(untouched["auto"], true, "a command ran on the bus owner");

        // Without any socket the bus name is the way to a daemon as old as 0.2.0.
        let out = super::run(command(&["status"])).await;
        assert_eq!(json_of(&out)["data"]["auto"], true);
        let out = super::run(command(&["quit"])).await;
        assert!(out.status.success(), "{out:?}");
        assert_ended(&session, &mut owner);
    }

    #[cfg(feature = "gui")]
    #[test]
    #[ignore = "needs Xvfb and dbus-daemon"]
    fn settings_name_the_missing_keyboard_library() {
        let session = Session::start();
        // The loader stops at the first match, and an empty file is not a library.
        let libs = session.path("lib");
        std::fs::create_dir_all(&libs).unwrap();
        for name in ["libxkbcommon-x11.so.0", "libxkbcommon-x11.so"] {
            std::fs::write(libs.join(name), "").unwrap();
        }
        let out = session
            .command(bin_path())
            .env("LD_LIBRARY_PATH", &libs)
            .args(["--json", "settings"])
            .output()
            .unwrap();
        let answer = json_of(&out);
        assert_eq!(answer["error"]["code"], "DISPLAY_BACKEND_ERROR");
        assert!(answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("libxkbcommon-x11.so"));
        assert_eq!(out.status.code(), Some(5));
    }
}
