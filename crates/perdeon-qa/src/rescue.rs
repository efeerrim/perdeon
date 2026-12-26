//! Runs the independent rescue tool. It is the only judge of the native display layout: perdeon's
//! own output is never used to decide whether the displays are back to normal.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::subprocess::{self, Output};

/// PowerShell may have to compile a P/Invoke helper on the first call.
const ACTION_LIMIT: Duration = Duration::from_secs(60);
/// How long displays, or a daemon restarted on a slow machine, may take to reach the expected layout.
const SETTLE_LIMIT: Duration = Duration::from_secs(12);
const READY_LIMIT: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Failed,
    /// Exit code 3: this session offers no native mechanism.
    Unsupported,
    /// Exit code 4: the layout differs from the snapshot (`verify` only).
    Differs,
}

impl Verdict {
    fn from_code(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::Ok,
            Some(3) => Self::Unsupported,
            Some(4) => Self::Differs,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub verdict: Verdict,
    pub detail: String,
    pub took: Duration,
}

impl Outcome {
    fn from_output(out: &Output) -> Self {
        Self {
            verdict: Verdict::from_code(out.code),
            detail: format!("{}; {}", out.ending(), out.tail()),
            took: out.took,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rescue {
    tool: PathBuf,
    dir: PathBuf,
}

impl Rescue {
    pub fn new(tool: &Path, root: &Path) -> Result<Self> {
        let tool = std::path::absolute(tool).context("resolve rescue path")?;
        std::fs::create_dir_all(root).context("create rescue root")?;
        let stamp = crate::host::compact_timestamp();
        // Two runs within one second must not share a snapshot directory.
        for n in 0..100 {
            let name = if n == 0 {
                stamp.clone()
            } else {
                format!("{stamp}-{n:02}")
            };
            let dir = root.join(name);
            match create_private_dir(&dir) {
                Ok(()) => return Ok(Self { tool, dir }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err).context("create rescue directory"),
            }
        }
        bail!("no free rescue directory name")
    }

    fn command(&self, action: &str, watch: Option<(u32, u64)>) -> Command {
        let is_powershell = self
            .tool
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ps1"));
        let mut cmd = if is_powershell {
            let mut cmd = Command::new(powershell());
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
            ])
            .arg("-File")
            .arg(&self.tool)
            .args(["-Action", action, "-Dir"])
            .arg(&self.dir);
            if let Some((pid, limit)) = watch {
                cmd.args(["-ParentPid", &pid.to_string()])
                    .args(["-TimeoutSec", &limit.to_string()]);
            }
            cmd
        } else {
            // Through bash, because unpacking a kit can drop the executable bit.
            let mut cmd = Command::new("/bin/bash");
            cmd.arg(&self.tool).arg(action).arg("--dir").arg(&self.dir);
            if let Some((pid, limit)) = watch {
                cmd.args(["--pid", &pid.to_string()])
                    .args(["--timeout", &limit.to_string()]);
            }
            cmd
        };
        // Diagnostics go into the English report details, whatever the system language is.
        cmd.current_dir(&self.dir).env("PERDEON_RESCUE_LANG", "en");
        cmd
    }

    fn run(&self, action: &str) -> Outcome {
        match subprocess::run(self.command(action, None), None, ACTION_LIMIT) {
            Ok(out) => Outcome::from_output(&out),
            Err(err) => Outcome {
                verdict: Verdict::Failed,
                detail: format!("{err:#}"),
                took: Duration::ZERO,
            },
        }
    }

    pub fn snapshot(&self) -> Outcome {
        self.run("snapshot")
    }

    pub fn restore(&self) -> Outcome {
        self.run("restore")
    }

    pub fn verify(&self) -> Outcome {
        self.run("verify")
    }

    /// Repeats `verify` until it returns `wanted`. Displays need a moment to settle after a change.
    pub fn verify_until(&self, wanted: Verdict) -> Outcome {
        let started = Instant::now();
        let mut outcome = self.verify();
        while outcome.verdict != wanted && started.elapsed() < SETTLE_LIMIT {
            std::thread::sleep(Duration::from_millis(500));
            outcome = self.verify();
        }
        outcome.took = started.elapsed();
        outcome
    }

    pub fn write_daemon_pid(&self, pid: u32) -> Result<()> {
        std::fs::write(self.dir.join("daemon.pid"), format!("{pid}\n")).context("write daemon.pid")
    }

    pub fn clear_daemon_pid(&self) {
        let _ = std::fs::remove_file(self.dir.join("daemon.pid"));
    }

    pub fn mark_done(&self) -> Result<()> {
        std::fs::write(self.dir.join("done"), "done\n").context("write done marker")
    }

    /// Content of the `rescued` file, which exists only when the watchdog had to act.
    pub fn rescued(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("rescued")).ok()
    }

    /// Starts the watchdog fully detached and waits until it reports that it is armed.
    pub fn arm_watchdog(&self, limit_secs: u64) -> Result<Watchdog> {
        let mut cmd = detached(self.command("watch", Some((std::process::id(), limit_secs))))?;
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().context("start watchdog")?;
        let ready = self.dir.join("watch.ready");
        let until = Instant::now() + READY_LIMIT;
        while Instant::now() < until {
            if ready.exists() {
                return Ok(Watchdog { child });
            }
            if let Some(status) = child.try_wait().context("wait for watchdog")? {
                bail!("watchdog ended before it was armed ({status})");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        bail!("watchdog did not become ready in time")
    }
}

pub struct Watchdog {
    child: Child,
}

impl Watchdog {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Waits for the watchdog to notice the `done` marker and leave.
    pub fn wait_gone(&mut self) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if !self.alive() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(windows)]
    std::fs::create_dir(dir)
}

fn powershell() -> PathBuf {
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    system
        .map(|root| root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

/// Unix: re-executes this binary as a tiny launcher that calls `setsid` and then becomes the
/// watchdog, so closing the terminal cannot reach it.
#[cfg(unix)]
fn detached(inner: Command) -> Result<Command> {
    let mut cmd = Command::new(std::env::current_exe().context("locate perdeon-qa")?);
    cmd.arg(crate::DETACH_ARG)
        .arg(inner.get_program())
        .args(inner.get_args())
        .envs(inner.get_envs().filter_map(|(k, v)| Some((k, v?))));
    if let Some(dir) = inner.get_current_dir() {
        cmd.current_dir(dir);
    }
    Ok(cmd)
}

/// Windows: an invisible console of its own keeps the watchdog clear of Ctrl+C and window close.
#[cfg(windows)]
fn detached(mut inner: Command) -> Result<Command> {
    subprocess::shield_from_terminal(&mut inner);
    Ok(inner)
}

/// Body of the hidden launcher process. Returns only when something went wrong.
#[cfg(unix)]
pub fn become_detached(args: &[std::ffi::OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let Some((program, rest)) = args.split_first() else {
        return std::io::Error::from(std::io::ErrorKind::InvalidInput);
    };
    if let Err(err) = rustix::process::setsid() {
        return err.into();
    }
    Command::new(program).args(rest).exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_contract() {
        assert_eq!(Verdict::from_code(Some(0)), Verdict::Ok);
        assert_eq!(Verdict::from_code(Some(1)), Verdict::Failed);
        assert_eq!(Verdict::from_code(Some(2)), Verdict::Failed);
        assert_eq!(Verdict::from_code(Some(3)), Verdict::Unsupported);
        assert_eq!(Verdict::from_code(Some(4)), Verdict::Differs);
        assert_eq!(Verdict::from_code(None), Verdict::Failed);
    }

    #[test]
    fn both_tool_flavours_get_their_own_argument_style() {
        let root = tempfile::tempdir().unwrap();
        let args = |tool: &str| {
            let rescue = Rescue::new(Path::new(tool), root.path()).unwrap();
            let cmd = rescue.command("watch", Some((42, 600)));
            cmd.get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let sh = args("rescue.sh");
        assert_eq!(sh[1..3], ["watch".to_string(), "--dir".to_string()]);
        assert_eq!(
            sh[4..],
            ["--pid", "42", "--timeout", "600"].map(String::from)
        );
        let ps = args("rescue.ps1");
        assert!(ps.windows(2).any(|w| w == ["-Action", "watch"]));
        assert!(ps.windows(2).any(|w| w == ["-ParentPid", "42"]));
        assert!(ps.windows(2).any(|w| w == ["-TimeoutSec", "600"]));
    }

    #[test]
    fn runs_in_the_same_second_get_separate_directories() {
        let root = tempfile::tempdir().unwrap();
        let make = || Rescue::new(Path::new("r.sh"), root.path()).unwrap();
        assert_ne!(make().dir, make().dir);
    }
}
