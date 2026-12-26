//! One window at a time: starting Perdeon again brings the open window to the front.
//!
//! The window holds a lock. A second start leaves a request file next to it, and the first window
//! answers by removing the file. Wayland lets no program raise its own window, so there the first
//! one ends and the second takes over, unless something in it is not saved yet.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;

use crate::state::{default_lock_path, InstanceLock, StateError};

const LOOK_EVERY: Duration = Duration::from_millis(200);
const PATIENCE: u32 = 12;

#[derive(Default)]
pub(super) struct OnlyWindow {
    held: Option<(InstanceLock, PathBuf)>,
    /// Kept up to date by the window: nothing is lost if it ends now.
    pub(super) all_saved: Arc<AtomicBool>,
}

impl OnlyWindow {
    /// `None` if another window answered and this start is done.
    pub(super) fn claim(config_path: &Path) -> Option<Self> {
        // Windows for other settings files are separate on purpose.
        if config_path != crate::config::default_config_path() {
            return Some(Self::default());
        }
        let lock_path = default_lock_path().with_file_name("perdeon-window.lock");
        let request = lock_path.with_extension("raise");
        for attempt in 0..PATIENCE {
            match InstanceLock::acquire(&lock_path) {
                Ok(lock) => {
                    let _ = std::fs::remove_file(&request);
                    return Some(Self {
                        held: Some((lock, request)),
                        all_saved: Arc::default(),
                    });
                }
                Err(StateError::AlreadyRunning { .. }) => {}
                // Without a lock file there is no way to tell, and a window is better than none.
                Err(_) => return Some(Self::default()),
            }
            if attempt == 0 && std::fs::write(&request, b"").is_err() {
                return Some(Self::default());
            }
            std::thread::sleep(LOOK_EVERY);
        }
        if request.exists() {
            // The other window does not answer.
            let _ = std::fs::remove_file(&request);
            return Some(Self::default());
        }
        None
    }

    /// Answers later starts for as long as the window is open.
    pub(super) fn watch(&self, ctx: &egui::Context) {
        let Some((_, request)) = &self.held else {
            return;
        };
        let (request, ctx, all_saved) = (request.clone(), ctx.clone(), self.all_saved.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(LOOK_EVERY);
            if !request.exists() || std::fs::remove_file(&request).is_err() {
                continue;
            }
            if on_wayland() && all_saved.load(Ordering::Relaxed) {
                std::process::exit(0);
            }
            for command in [
                egui::ViewportCommand::Minimized(false),
                egui::ViewportCommand::Focus,
                egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
            ] {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, command);
            }
            ctx.request_repaint();
        });
    }
}

pub(super) fn on_wayland() -> bool {
    cfg!(target_os = "linux")
        && !std::env::var_os("WAYLAND_DISPLAY")
            .unwrap_or_default()
            .is_empty()
}
