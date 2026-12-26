//! Child processes with a hard timeout, isolated from the terminal's Ctrl+C.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

const POLL: Duration = Duration::from_millis(15);

#[derive(Debug, Default)]
pub struct Output {
    /// `None` when the child was killed by a signal or by the timeout.
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub took: Duration,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Short description of how the process ended, for report details.
    pub fn ending(&self) -> String {
        match self.code {
            _ if self.timed_out => "timed out".into(),
            Some(code) => format!("exit code {code}"),
            None => "killed by a signal".into(),
        }
    }

    /// Last non-empty output, preferring stderr.
    pub fn tail(&self) -> String {
        let source = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        last_lines(source, 6)
    }
}

pub fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join(" | ")
}

/// Keeps Ctrl+C and console-close events away from the child, so only the harness reacts to them.
pub fn shield_from_terminal(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
}

/// Runs `cmd` to completion or kills it (and its process group) after `timeout`.
pub fn run(mut cmd: Command, stdin: Option<&str>, timeout: Duration) -> Result<Output> {
    shield_from_terminal(&mut cmd);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let started = Instant::now();
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().with_context(|| format!("start {program}"))?;

    let stdout = collect(child.stdout.take());
    let stderr = collect(child.stderr.take());
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // A child that exits early closes the pipe; its exit code tells the story, not this error.
        let _ = pipe.write_all(text.as_bytes());
    }

    let (code, timed_out) = loop {
        if let Some(status) = child.try_wait().context("wait for child")? {
            break (status.code(), false);
        }
        if started.elapsed() >= timeout {
            kill_tree(&mut child);
            break (None, true);
        }
        std::thread::sleep(POLL);
    };
    Ok(Output {
        code,
        timed_out,
        stdout: received(&stdout),
        stderr: received(&stderr),
        took: started.elapsed(),
    })
}

/// Reads a pipe on its own thread so a full pipe can never deadlock the child.
fn collect(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    rx
}

/// Drains the reader. The quiet limit matters when a grandchild keeps the pipe open.
fn received(rx: &mpsc::Receiver<Vec<u8>>) -> String {
    let mut bytes = Vec::new();
    while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(500)) {
        bytes.extend(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    #[cfg(windows)]
    kill_pid(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Hard-kills one process that this harness started. Only called while the PID is still ours.
pub fn kill_pid(pid: u32) {
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill.exe");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        shield_from_terminal(&mut cmd);
        let _ = cmd.status();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    }

    #[test]
    fn captures_streams_and_exit_code() {
        let out = run(
            sh("cat; echo err >&2; exit 4"),
            Some("in"),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!((out.code, out.stdout.as_str()), (Some(4), "in"));
        assert_eq!(out.tail(), "err");
        assert_eq!(out.ending(), "exit code 4");
    }

    #[test]
    fn timeout_kills_the_whole_group() {
        let out = run(sh("sleep 30 & sleep 30"), None, Duration::from_millis(200)).unwrap();
        assert!(out.timed_out && out.code.is_none());
        assert!(out.took < Duration::from_secs(5));
        assert_eq!(out.ending(), "timed out");
    }

    #[test]
    fn missing_program_is_an_error() {
        assert!(run(Command::new("/nonexistent/x"), None, Duration::from_secs(1)).is_err());
    }
}
