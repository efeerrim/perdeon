//! Black-box client for the perdeon binary, always confined to a private sandbox.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;
use tempfile::TempDir;

use crate::interrupt;
use crate::subprocess::{self, last_lines, shield_from_terminal, Output};

const CALL_LIMIT: Duration = Duration::from_secs(20);
const START_LIMIT: Duration = Duration::from_secs(20);
const EXIT_LIMIT: Duration = Duration::from_secs(10);

/// PID of the running test daemon, or 0. Global so the panic hook can stop it.
static DAEMON_PID: AtomicU32 = AtomicU32::new(0);

/// Which D-Bus session bus a child may see (Linux only; ignored elsewhere).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bus {
    /// Compositor queries on GNOME and KDE need the real session bus.
    Session,
    /// Control calls must never reach another daemon through perdeon's D-Bus fallback.
    None,
}

/// Parsed result of one `perdeon --json ...` call.
#[derive(Debug, Default)]
pub struct Reply {
    pub ok: bool,
    pub code: Option<i32>,
    pub data: Value,
    pub error_code: String,
    pub error_message: String,
    pub took: Duration,
}

impl Reply {
    pub fn describe(&self) -> String {
        if self.ok {
            return "ok".into();
        }
        let exit = self
            .code
            .map_or_else(|| "no exit code".into(), |c| format!("exit {c}"));
        format!("{exit}, {}: {}", self.error_code, self.error_message)
    }

    fn from_output(out: &Output) -> Self {
        let mut reply = Self {
            code: out.code,
            took: out.took,
            ..Default::default()
        };
        let Ok(envelope) = serde_json::from_str::<Value>(&out.stdout) else {
            reply.error_code = "UNREADABLE_OUTPUT".into();
            reply.error_message = format!("{}; {}", out.ending(), out.tail());
            return reply;
        };
        reply.ok = out.ok() && envelope["ok"] == Value::Bool(true);
        reply.data = envelope["data"].clone();
        let text = |key: &str| envelope["error"][key].as_str().unwrap_or("").to_string();
        reply.error_code = text("code");
        reply.error_message = text("message");
        reply
    }
}

pub struct Perdeon {
    bin: PathBuf,
    sandbox: TempDir,
    endpoint: String,
}

impl Perdeon {
    pub fn new(bin: &Path) -> Result<Self> {
        let bin = std::path::absolute(bin).context("resolve perdeon path")?;
        let build = |root: &Path| {
            tempfile::Builder::new()
                .prefix("perdeon-qa-")
                .tempdir_in(root)
        };
        let mut sandbox = build(&std::env::temp_dir()).context("create sandbox directory")?;
        // Unix socket paths are limited to about 104 bytes; fall back when TMPDIR is very long.
        if cfg!(unix) && sandbox.path().as_os_str().len() > 85 {
            sandbox = build(Path::new("/tmp")).context("create sandbox directory")?;
        }
        let endpoint = if cfg!(windows) {
            let name = sandbox.path().file_name().unwrap_or_default();
            format!(r"\\.\pipe\{}", name.to_string_lossy())
        } else {
            sandbox.path().join("ipc.sock").display().to_string()
        };
        std::fs::create_dir(sandbox.path().join("state")).context("create sandbox state")?;
        Ok(Self {
            bin,
            sandbox,
            endpoint,
        })
    }

    pub fn dir(&self) -> &Path {
        self.sandbox.path()
    }

    /// Files a daemon would have created inside the sandbox.
    pub fn daemon_traces(&self) -> Vec<&'static str> {
        ["state/perdeon.lock", "state/state.json", "ipc.sock"]
            .into_iter()
            .filter(|f| self.dir().join(f).exists())
            .collect()
    }

    fn command(&self, bus: Bus) -> Command {
        let mut cmd = Command::new(&self.bin);
        cmd.current_dir(self.dir())
            // The destructive QA harness already has a separate rescue supervisor.
            .env("PERDEON_EXTERNAL_SUPERVISOR", "1")
            .env("PERDEON_STATE_DIR", self.dir().join("state"))
            .env("PERDEON_IPC_ENDPOINT", &self.endpoint);
        if bus == Bus::None {
            let dead = format!("unix:path={}", self.dir().join("no-bus").display());
            cmd.env("DBUS_SESSION_BUS_ADDRESS", dead);
        }
        cmd
    }

    pub fn version(&self) -> Result<Output> {
        let mut cmd = self.command(Bus::None);
        cmd.arg("--version");
        subprocess::run(cmd, None, CALL_LIMIT)
    }

    fn json(&self, bus: Bus, config: Option<&Path>, args: &[&str]) -> Reply {
        let mut cmd = self.command(bus);
        cmd.arg("--json");
        if let Some(path) = config {
            cmd.arg("--config").arg(path);
        }
        cmd.args(args);
        match subprocess::run(cmd, None, CALL_LIMIT) {
            Ok(out) => Reply::from_output(&out),
            Err(err) => Reply {
                error_code: "NOT_STARTED".into(),
                error_message: format!("{err:#}"),
                ..Default::default()
            },
        }
    }

    /// Read-only question about the live desktop (`capabilities`, `displays`).
    pub fn query(&self, args: &[&str]) -> Reply {
        self.json(Bus::Session, None, args)
    }

    /// Any other call; can only ever reach this sandbox's own daemon.
    pub fn call(&self, config: &Path, args: &[&str]) -> Reply {
        self.json(Bus::None, Some(config), args)
    }

    /// Feeds newline-delimited JSON-RPC to `perdeon mcp` and returns the raw output.
    pub fn mcp(&self, config: &Path, input: &str) -> Result<Output> {
        let mut cmd = self.command(Bus::None);
        cmd.arg("--config").arg(config).arg("mcp");
        subprocess::run(cmd, Some(input), CALL_LIMIT)
    }

    /// Starts the isolated daemon. `on_spawn` receives the PID before anything else happens, so the
    /// watchdog can already stop it if the harness dies during start-up.
    pub fn start_daemon(
        &self,
        config: &Path,
        on_spawn: impl FnOnce(u32) -> Result<()>,
    ) -> Result<Daemon> {
        let log_path = self.dir().join("daemon.log");
        let log = File::create(&log_path).context("create daemon log")?;
        let log_err = OpenOptions::new()
            .append(true)
            .open(&log_path)
            .context("open daemon log")?;
        let mut cmd = self.command(Bus::Session);
        cmd.arg("--config")
            .arg(config)
            .args(["daemon", "--ipc", &self.endpoint])
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log_err);
        shield_from_terminal(&mut cmd);
        let child = cmd.spawn().context("start perdeon daemon")?;
        DAEMON_PID.store(child.id(), Ordering::SeqCst);
        let daemon = Daemon {
            child: Some(child),
            log_path,
        };
        on_spawn(daemon.pid())?;
        Ok(daemon)
    }

    /// Waits until the daemon answers over IPC.
    pub fn wait_ready(&self, daemon: &mut Daemon, config: &Path) -> Result<Duration, String> {
        let started = Instant::now();
        while started.elapsed() < START_LIMIT {
            if let Some(ending) = daemon.ended() {
                return Err(format!(
                    "daemon stopped at start ({ending}): {}",
                    daemon.log_tail()
                ));
            }
            if self.call(config, &["status"]).ok {
                return Ok(started.elapsed());
            }
            if interrupt::requested() {
                return Err("interrupted while the daemon was starting".into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Err(format!(
            "daemon did not answer in time: {}",
            daemon.log_tail()
        ))
    }
}

/// The isolated test daemon. Dropping it kills the process, so none is ever left behind.
pub struct Daemon {
    child: Option<Child>,
    log_path: PathBuf,
}

impl Daemon {
    fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// How the process ended, or `None` while it is still running.
    pub fn ended(&mut self) -> Option<String> {
        let Some(child) = self.child.as_mut() else {
            return Some("already stopped".into());
        };
        let status = child.try_wait().ok().flatten()?;
        self.forget();
        Some(status.to_string())
    }

    fn forget(&mut self) {
        DAEMON_PID.store(0, Ordering::SeqCst);
        self.child = None;
    }

    /// Waits for a voluntary exit after `perdeon quit`.
    pub fn wait_exit(&mut self) -> bool {
        let until = Instant::now() + EXIT_LIMIT;
        while Instant::now() < until {
            if self.ended().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Simulates a crash: SIGKILL on Unix, TerminateProcess on Windows.
    pub fn hard_kill(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.forget();
    }

    pub fn log_tail(&self) -> String {
        last_lines(
            &std::fs::read_to_string(&self.log_path).unwrap_or_default(),
            5,
        )
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.child.is_some() {
            self.hard_kill();
        }
    }
}

/// Last resort for the panic hook, which has no access to the `Daemon` value.
pub fn kill_running_daemon() {
    let pid = DAEMON_PID.swap(0, Ordering::SeqCst);
    if pid != 0 {
        subprocess::kill_pid(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(code: i32, stdout: &str) -> Output {
        Output {
            code: Some(code),
            stdout: stdout.into(),
            ..Default::default()
        }
    }

    #[test]
    fn success_and_error_envelopes_are_read() {
        let ok = Reply::from_output(&output(0, r#"{"ok":true,"data":{"mode":"poster"}}"#));
        assert!(ok.ok);
        assert_eq!(ok.data["mode"], "poster");
        let bad = r#"{"ok":false,"error":{"code":"UNSUPPORTED_CAPABILITY","message":"no"}}"#;
        let err = Reply::from_output(&output(6, bad));
        assert!(!err.ok);
        assert_eq!(err.describe(), "exit 6, UNSUPPORTED_CAPABILITY: no");
    }

    #[test]
    fn an_ok_envelope_with_a_failing_exit_code_is_not_ok() {
        assert!(!Reply::from_output(&output(1, r#"{"ok":true,"data":{}}"#)).ok);
    }

    #[test]
    fn garbage_output_is_reported_as_unreadable() {
        let reply = Reply::from_output(&output(0, "hello"));
        assert!(!reply.ok);
        assert_eq!(reply.error_code, "UNREADABLE_OUTPUT");
    }
}
