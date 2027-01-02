use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::config::{PointerGuard, PointerPolicy, PosterConfig};
use crate::core::types::{JailBackendKind, LayoutPlan, Rect, ScreenTopology};
use crate::poster::{ArtworkSignature, ComposedPoster};

/// A background artwork render request returned when non-blocking composition is requested.
#[derive(Debug, Clone)]
pub struct PendingArtworkJob {
    pub width: u16,
    pub height: u16,
    pub poster_cfg: PosterConfig,
    pub signature: ArtworkSignature,
}

/// Marks a layout change that failed after the screens had begun to change. The automation does not
/// repeat a mirror that fails like this, because every attempt is visible.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ScreensDisturbed(String);

impl ScreensDisturbed {
    /// Clients see the same message as before, and `err` can still be reached by its type.
    pub fn mark(err: anyhow::Error) -> anyhow::Error {
        let message = err.to_string();
        err.context(Self(message))
    }
}

/// Platform-independent display, poster surface, and pointer confinement backend contract.
/// Implemented by Linux X11, Linux Wayland, Windows 10/11 Win32, macOS Quartz/AppKit, and test fakes.
pub trait DisplayBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology>;

    /// Opaque monitor identity, independent of the connector and desktop coordinates.
    fn monitor_identity(&self, _name: &str) -> Option<String> {
        None
    }

    fn apply_layout_for_mirror(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool>;

    fn apply_layout_for_poster(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool>;

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<()>;

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        self.sync_poster_windows(targets, poster_cfg, force_redraw)?;
        Ok(Vec::new())
    }

    fn apply_composed_poster(&mut self, _composed: ComposedPoster) -> Result<()> {
        Ok(())
    }

    /// File-based desktop extensions may only accept a still image.
    fn supports_video_frames(&self) -> bool {
        true
    }

    fn close_all_poster_windows(&mut self);

    fn enable_pointer_jail(&mut self, primary: Rect, screen: (u16, u16)) -> Result<()>;

    #[allow(clippy::too_many_arguments)]
    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        _allowed_rects: &[Rect],
        _blocked_rects: &[Rect],
        screen: (u16, u16),
    ) -> Result<()> {
        if policy == PointerPolicy::Disabled {
            self.disable_pointer_jail();
            Ok(())
        } else {
            self.enable_pointer_jail(primary, screen)
        }
    }

    fn rearm_pointer_jail(&mut self, primary: Rect, screen: (u16, u16)) -> Result<()> {
        self.disable_pointer_jail();
        self.enable_pointer_jail(primary, screen)
    }

    #[allow(clippy::too_many_arguments)]
    fn rearm_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        _allowed_rects: &[Rect],
        _blocked_rects: &[Rect],
        screen: (u16, u16),
    ) -> Result<()> {
        if policy == PointerPolicy::Disabled {
            self.disable_pointer_jail();
            Ok(())
        } else {
            self.rearm_pointer_jail(primary, screen)
        }
    }

    /// How firmly the pointer is held from the next `enable_pointer_jail` on. Only macOS has a choice.
    fn set_pointer_guard(&mut self, _guard: PointerGuard) {}

    fn disable_pointer_jail(&mut self);

    fn poll_pointer_jail(&mut self);

    fn jail_status(&self) -> (bool, JailBackendKind, usize);

    fn has_active_poster_windows(&self) -> bool;

    fn poster_window_outputs(&self) -> Vec<String>;

    fn backup_windows(&self) -> Vec<(u32, Rect)> {
        Vec::new()
    }

    /// Why this backend cannot draw a poster curtain in the current session, if it cannot.
    fn poster_surface_unavailable(&self) -> Option<String> {
        None
    }

    /// Whether the display server accepts outputs positioned left of or above `(0, 0)`.
    fn supports_negative_origin(&self) -> bool {
        false
    }

    /// Whether `is_primary` is only inferred from output positions because the display server has no
    /// notion of a primary output. The guess changes whenever outputs are moved, so an automatic
    /// primary is then kept by name instead of being resolved again.
    fn primary_is_guessed(&self) -> bool {
        false
    }

    /// Why nobody can tell right now which output is the primary one, although this desktop has one.
    /// An automatic guess could then cover the main screen of the user, so it is refused.
    fn primary_unknown(&self) -> Option<String> {
        None
    }

    /// Desktop scales by output that the recorded layouts cannot carry. They are saved with them.
    fn known_scales(&self) -> BTreeMap<String, f64> {
        BTreeMap::new()
    }

    /// Takes over the scales an earlier run saved, as far as they cannot be read any more.
    fn recall_scales(&mut self, _scales: &BTreeMap<String, f64>) {}

    /// Set once the connection to the display server is gone for good, with the reason.
    fn connection_lost(&self) -> Option<String> {
        None
    }

    /// Puts back the layout the user had before Perdeon first changed it. `mirrored` tells whether
    /// that layout was itself a mirror the user had set up. Outputs that are active in `topology`
    /// but absent from `plan` were switched off back then and have to be switched off again.
    fn restore_original_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        mirrored: bool,
    ) -> Result<bool> {
        if mirrored {
            self.apply_layout_for_mirror(topology, plan)
        } else {
            self.apply_layout_for_poster(topology, plan)
        }
    }

    /// Called when the layout is how the user wants it, even if outputs are mirrored: they have arranged
    /// them in poster mode, or a quit has put the original layout back. What was stored to
    /// undo a mirror of Perdeon does not apply any more. A change that only affects the modes, like
    /// that of a full-screen game, is not reported.
    fn on_external_layout_change(&mut self) {}

    fn set_window_guard(&mut self, _strict: bool, _evacuate: bool, _primary: Option<Rect>) {}

    fn set_randr_events_enabled(&mut self, _enabled: bool) -> bool {
        false
    }

    fn shutdown(&mut self);

    /// The time all waiting and every deadline of the controller goes by. Only a simulated display
    /// server has a clock of its own, which lets a test run through hours of timers at once.
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn pause(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}
