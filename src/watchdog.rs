//! A second process owns the fallback cover and blocks on a private pipe, not on a
//! PID or a timer. Only an unplanned EOF while protecting a display permits takeover.
use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use crate::core::types::Rect;
use tracing::warn;

const WAIT: &str = "PERDEON_WATCHDOG_PIPE";
const EXTERNAL: &str = "PERDEON_EXTERNAL_SUPERVISOR";
const MAX_BURST: u8 = 3;
// Only the CLI's daemon entry point is safe to re-execute. Library callers may
// have a different main() with side effects and no implementation of this pipe.
const EMBEDDED: u8 = u8::MAX;
static GENERATION: AtomicU8 = AtomicU8::new(EMBEDDED);
type Covers = Vec<(u32, Rect)>;

#[derive(Default)]
pub(crate) struct Watchdog {
    child: Option<Child>,
    covers: Option<Covers>,
    pending: bool,
    check: Option<Instant>,
}

impl Watchdog {
    pub fn active(&self) -> bool {
        self.check.is_some()
    }

    pub fn start(&mut self) -> bool {
        let generation = GENERATION.load(Ordering::Relaxed);
        if generation == EMBEDDED {
            return false;
        }
        if std::env::var_os(EXTERNAL).as_deref() != Some(std::ffi::OsStr::new("1")) {
            self.launch();
        }
        generation > 0
    }

    fn launch(&mut self) {
        self.check = Some(Instant::now() + Duration::from_secs(5));
        match spawn() {
            Ok(child) => {
                self.child = Some(child);
                self.send_layout();
            }
            Err(err) => warn!(%err, "The independent curtain watchdog is unavailable"),
        }
    }

    pub fn check(&mut self) {
        if !self.check.is_some_and(|next| Instant::now() >= next) {
            return;
        }
        if let Some(child) = &mut self.child {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                self.check = Some(Instant::now() + Duration::from_secs(5));
                if self.pending {
                    self.send_layout();
                }
                return;
            }
            warn!("The curtain watchdog exited. Replacing it");
            self.child = None;
        }
        self.launch();
    }

    pub fn protect(&mut self, covers: Covers) {
        if self.check.is_none() || self.covers.as_ref() == Some(&covers) {
            return;
        }
        self.covers = Some(covers);
        self.send_layout();
        release_previous();
    }

    fn send_layout(&mut self) {
        if let (Some(covers), Some(input)) = (
            &self.covers,
            self.child.as_mut().and_then(|c| c.stdin.as_mut()),
        ) {
            // Only a window ID and rectangle per screen. No artwork, paths or IPC commands.
            let mut line = serde_json::to_vec(covers).unwrap_or_default();
            if line.len() > 4000 {
                line = b"[]".to_vec();
            }
            line.push(b'\n');
            if let Err(err) = input.write_all(&line) {
                if !self.pending {
                    warn!(%err, "The watchdog could not receive the new display layout");
                }
                self.pending = true;
            } else {
                self.pending = false;
            }
        }
    }

    pub fn stop(&mut self) {
        self.check = None;
        self.covers = None;
        release_previous();
        if let Some(mut child) = self.child.take() {
            if let Some(mut input) = child.stdin.take() {
                if input.write_all(b"quit\n").is_err() {
                    // Closing a full pipe first could be mistaken for a crash.
                    let _ = child.kill();
                }
            }
            let until = Instant::now() + Duration::from_millis(300);
            while Instant::now() < until {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn() -> std::io::Result<Child> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(std::env::args_os().skip(1))
        .env(WAIT, GENERATION.load(Ordering::Relaxed).to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    }
    let child = cmd.spawn()?;
    #[cfg(target_os = "linux")]
    if let Some(pipe) = &child.stdin {
        // A stopped watchdog must never block the display thread. Each message
        // fits into Linux PIPE_BUF, so a failed write cannot leave a partial line.
        use rustix::fs::{fcntl_setfl, OFlags};
        if let Err(err) = fcntl_setfl(pipe, OFlags::NONBLOCK) {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(err.into());
        }
    }
    Ok(child)
}

/// Runs before creating the runtime or initializing AppKit. A takeover uses the same
/// executable, arguments, state directory, session, IPC endpoint and exclusive lock.
pub(crate) fn enter() -> bool {
    let Ok(value) = std::env::var(WAIT) else {
        GENERATION.store(0, Ordering::Relaxed);
        return true;
    };
    std::env::remove_var(WAIT);
    let Ok(mut generation) = value.parse::<u8>() else {
        return false;
    };
    let since = Instant::now();
    if !wait(std::io::stdin().lock(), update_cover) {
        return false;
    }
    if since.elapsed() >= Duration::from_secs(60) {
        generation = 0;
    }
    if generation >= MAX_BURST {
        return false;
    }
    GENERATION.store(generation + 1, Ordering::Relaxed);
    true
}

fn wait(mut pipe: impl BufRead, mut update: impl FnMut(&Covers)) -> bool {
    let mut armed = false;
    loop {
        let mut line = String::new();
        use std::io::Read;
        match pipe.by_ref().take(4096).read_line(&mut line) {
            Ok(0) => return armed,
            Ok(_) if line == "quit\n" => return false,
            Ok(_) if line.ends_with('\n') => {
                if let Ok(covers) = serde_json::from_str::<Covers>(&line) {
                    update(&covers);
                    armed = true;
                }
            }
            _ => return armed,
        }
    }
}

#[cfg(target_os = "linux")]
static BACKUP: std::sync::Mutex<Option<x11rb::rust_connection::RustConnection>> =
    std::sync::Mutex::new(None);

fn release_previous() {
    #[cfg(target_os = "linux")]
    BACKUP.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn update_cover(covers: &Covers) {
    #[cfg(target_os = "linux")]
    {
        let new = if covers.is_empty() {
            None
        } else {
            underlay(covers).ok()
        };
        *BACKUP.lock().unwrap_or_else(|e| e.into_inner()) = new;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = covers;
}

// A separate X client owns opaque, non-focusing backgrounds immediately below
// strict posters. No repaint or daemon response is necessary when a poster dies.
#[cfg(target_os = "linux")]
fn underlay(covers: &Covers) -> anyhow::Result<x11rb::rust_connection::RustConnection> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ConfigureWindowAux, ConnectionExt, CreateWindowAux, StackMode, WindowClass,
    };
    let (conn, screen) = x11rb::connect(None)?;
    let root = &conn.setup().roots[screen];
    for &(poster, r) in covers {
        let mut sibling = poster;
        for _ in 0..8 {
            let parent = conn.query_tree(sibling)?.reply()?.parent;
            if parent == root.root {
                break;
            }
            sibling = parent;
        }
        let win = conn.generate_id()?;
        conn.create_window(
            root.root_depth,
            win,
            root.root,
            r.x,
            r.y,
            r.width,
            r.height,
            0,
            WindowClass::INPUT_OUTPUT,
            root.root_visual,
            &CreateWindowAux::new()
                .background_pixel(root.black_pixel)
                .override_redirect(1),
        )?
        .check()?;
        conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .sibling(sibling)
                .stack_mode(StackMode::BELOW),
        )?
        .check()?;
        conn.map_window(win)?.check()?;
    }
    conn.flush()?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedding_the_library_cannot_spawn_the_host_program() {
        let mut guard = Watchdog::default();
        assert!(!guard.start());
        assert!(!guard.active());
    }

    #[test]
    fn only_a_crash_after_arming_can_start_a_replacement() {
        for (input, recover) in [
            ("", false),
            ("quit\n", false),
            ("[]\nquit\n", false),
            ("[]\n", true),
            ("[]\n[", true),
            ("bad\n", false),
        ] {
            assert_eq!(wait(input.as_bytes(), |_| {}), recover);
        }
    }
}
