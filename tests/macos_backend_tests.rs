//! The macOS backend and the mode controller on displays in memory. The backend only calls the safe
//! functions of `perdeon_native::macos`, so with stand-ins for them it runs on every platform.

use std::time::{Duration, Instant};

// The backend is compiled once more here, against this crate instead of the real `perdeon_native`.
extern crate perdeon_native as native;
extern crate self as perdeon_native;

pub use native::*;
pub use perdeon::{config, core, poster};

#[allow(dead_code)]
#[path = "../src/platform/macos_backend.rs"]
mod macos_backend;

/// Quartz as documented: a transaction applies as a whole, every display that is touched by one
/// causes a notification, and a mirrored display has the place of the one it follows.
pub mod macos {
    use std::cell::RefCell;

    use crate::placement::{layout_differences, DisplayPlacement, MirrorError};
    use crate::{NativeRect, NativeSessionEvent, NativeTrayState};

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Display {
        pub id: u32,
        pub x: i32,
        /// `0` if the display has its own picture.
        pub mirror_of: u32,
    }

    #[derive(Default)]
    pub struct Desktop {
        pub displays: Vec<Display>,
        /// Committed transactions, each of which makes the screens go black.
        pub transactions: usize,
        pub events: Vec<NativeSessionEvent>,
        pub curtains: Vec<(String, i32)>,
        /// Accept a mirror without setting it up.
        pub ignores_mirror: bool,
        /// Where a display ends up that is given a place of its own, whatever was asked for.
        pub settles_at: Option<i32>,
        /// Whether the user has given the Accessibility permission.
        pub trusted: bool,
        pub pointer: Option<PointerOrder>,
    }

    thread_local! {
        static DESKTOP: RefCell<Desktop> = RefCell::default();
    }

    pub fn with<R>(f: impl FnOnce(&mut Desktop) -> R) -> R {
        DESKTOP.with(|d| f(&mut d.borrow_mut()))
    }

    impl Desktop {
        /// Somebody else changes the layout. One `(id, x, mirror_of)` per display.
        pub fn arrange(&mut self, displays: &[(u32, i32, u32)]) {
            let new = displays.iter();
            let new = new.map(|&(id, x, mirror_of)| Display { id, x, mirror_of });
            self.displays = new.collect();
            self.notify();
        }

        fn notify(&mut self) {
            let changed = self.displays.iter();
            self.events
                .extend(changed.map(|_| NativeSessionEvent::DisplayChanged));
        }

        fn commit(&mut self, change: impl Fn(&mut Display)) {
            self.displays.iter_mut().for_each(change);
            if let Some(x) = self.settles_at {
                let secondary = self.displays.iter_mut().skip(1);
                secondary.for_each(|d| d.x = x);
            }
            self.transactions += 1;
            self.notify();
        }
    }

    #[derive(Clone)]
    pub struct MacOsDisplaySnapshot {
        displays: Vec<Display>,
        placements: Vec<DisplayPlacement>,
    }

    impl MacOsDisplaySnapshot {
        pub fn placements(&self) -> &[DisplayPlacement] {
            &self.placements
        }

        pub fn has_mirrored_displays(&self) -> bool {
            self.displays.iter().any(|d| d.mirror_of != 0)
        }

        pub fn all_mirror(&self, ids: &[u32], master: u32) -> bool {
            let place = self.origin(master);
            place.is_some() && ids.iter().all(|&id| self.origin(id) == place)
        }

        pub fn is_mirroring(&self, id: u32) -> bool {
            self.displays.iter().any(|d| d.id == id && d.mirror_of != 0)
        }

        pub fn origin(&self, id: u32) -> Option<(i32, i32)> {
            let index = self.displays.iter().position(|d| d.id == id)?;
            Some((self.placements[index].x, self.placements[index].y))
        }
    }

    pub fn capture_display_snapshot() -> Result<MacOsDisplaySnapshot, String> {
        let displays = with(|desktop| desktop.displays.clone());
        let shown = |d: &Display| displays.iter().find(|m| m.id == d.mirror_of).map(|m| m.x);
        let placements = displays.iter().map(|d| DisplayPlacement {
            display: format!("cg:{}", d.id),
            source: format!("cg:{}", if d.mirror_of == 0 { d.id } else { d.mirror_of }),
            x: shown(d).unwrap_or(d.x),
            y: 0,
            width: 1920,
            height: 1080,
            pixel_width: 1920,
            pixel_height: 1080,
            refresh_mhz: 60_000,
            rotation_degrees: 0,
        });
        Ok(MacOsDisplaySnapshot {
            placements: placements.collect(),
            displays,
        })
    }

    pub fn mirror_displays(ids: &[u32], master: u32) -> Result<(), MirrorError> {
        with(|desktop| {
            let ignored = desktop.ignores_mirror;
            desktop.commit(|d| {
                if ids.contains(&d.id) && !ignored {
                    d.mirror_of = master;
                }
            });
            if ignored {
                return Err(MirrorError::Failed("not mirrored".into()));
            }
            Ok(())
        })
    }

    pub fn extend_displays(
        origins: &[(u32, i32, i32)],
        _before: Option<&MacOsDisplaySnapshot>,
    ) -> Result<Vec<String>, String> {
        with(|desktop| {
            desktop.commit(|d| {
                if let Some((_, x, _)) = origins.iter().find(|o| o.0 == d.id) {
                    (d.x, d.mirror_of) = (*x, 0);
                }
            });
        });
        Ok(Vec::new())
    }

    pub fn restore_display_snapshot(snapshot: &MacOsDisplaySnapshot) -> Result<(), String> {
        with(|desktop| {
            desktop.commit(|d| {
                if let Some(saved) = snapshot.displays.iter().find(|s| s.id == d.id) {
                    *d = saved.clone();
                }
            });
        });
        let now = capture_display_snapshot()?;
        let differences = layout_differences(&snapshot.placements, &now.placements);
        differences
            .is_empty()
            .then_some(())
            .ok_or("different".into())
    }

    pub fn is_accessibility_trusted() -> bool {
        with(|desktop| desktop.trusted)
    }

    pub fn clamp_pointer_if_outside(_: &[NativeRect], _: NativeRect) -> Result<bool, String> {
        Ok(false)
    }

    pub struct MacOsPosterSpec {
        pub output_name: String,
        pub rect: NativeRect,
        pub strict_above: bool,
        pub background_rgba: [u8; 4],
        pub rgba: Option<std::sync::Arc<Vec<u8>>>,
    }

    pub struct PointerOrder {
        pub allowed: Vec<NativeRect>,
        pub fallback: NativeRect,
        pub strict: bool,
    }

    pub enum PointerKeeper {
        EventTap,
        Follower,
    }

    /// The main thread with its panels and notifications.
    pub struct MacOsHostHandle;

    impl MacOsHostHandle {
        pub fn sync_posters(&self, specs: Vec<MacOsPosterSpec>) {
            let shown = specs.into_iter().map(|s| (s.output_name, s.rect.x));
            with(|desktop| desktop.curtains = shown.collect());
        }

        pub fn clear_posters(&self) {
            with(|desktop| desktop.curtains.clear());
        }

        pub fn drain_events(&self) -> Vec<NativeSessionEvent> {
            with(|desktop| std::mem::take(&mut desktop.events))
        }

        pub fn active_poster_outputs(&self) -> Vec<String> {
            with(|desktop| desktop.curtains.iter().map(|c| c.0.clone()).collect())
        }

        pub fn update_menu(&self, _: NativeTrayState) {}

        pub fn set_pointer_confinement(&self, order: Option<PointerOrder>) {
            with(|desktop| desktop.pointer = order);
        }

        pub fn pointer_keeper(&self) -> Option<PointerKeeper> {
            with(|desktop| {
                desktop.pointer.as_ref().map(|order| match order.strict {
                    true => PointerKeeper::EventTap,
                    false => PointerKeeper::Follower,
                })
            })
        }

        pub fn request_stop(&self) {}
    }

    /// Only used without a main thread, which the tests always provide.
    #[derive(Default)]
    pub struct MacOsPosterHost;

    impl MacOsPosterHost {
        pub fn new() -> Self {
            Self
        }

        pub fn sync_targets(&mut self, _: &[MacOsPosterSpec]) -> Result<(), String> {
            Ok(())
        }

        pub fn clear_all(&mut self) {}

        pub fn active_outputs(&self) -> Vec<String> {
            Vec::new()
        }
    }
}

pub mod platform {
    pub use perdeon::platform::*;

    use perdeon::core::types::ScreenTopology;
    use perdeon_native::{NativeDisplay, NativeRect};

    pub fn query_monitors_platform() -> anyhow::Result<ScreenTopology> {
        let layout = crate::macos::capture_display_snapshot().map_err(anyhow::Error::msg)?;
        let displays = layout
            .placements()
            .iter()
            .zip(1..)
            .map(|(shown, id)| NativeDisplay {
                id: shown.display.clone(),
                numeric_id: id,
                name: shown.display.replace("cg:", "Display-"),
                connected: true,
                is_primary: id == 1,
                bounds: NativeRect {
                    x: shown.x,
                    y: shown.y,
                    width: shown.width,
                    height: shown.height,
                },
                refresh_hz: 60.0,
                scale_factor: 1.0,
                rotation_degrees: 0,
                is_mirrored: layout.is_mirroring(id),
            });
        Ok(topology_from_native_displays(displays.collect()))
    }
}

use config::{Config, PointerGuard, PosterOutputsSpec, ProtectionMode, RestoreMode};
use core::types::{JailBackendKind, RequestedMode};
use macos::{with, MacOsHostHandle};
use macos_backend::MacOsDisplayBackend;
use perdeon::core::backend::DisplayBackend;
use perdeon::modes::ModeController;
use perdeon::triggers::ProcessScanner;
use tempfile::TempDir;

type Layout = [(u32, i32, u32)];
const PANEL_AND_TV: &Layout = &[(1, 0, 0), (2, 1920, 0)];
const THREE_EXTENDED: &Layout = &[(1, 0, 0), (2, 1920, 0), (3, 3840, 0)];
const BOTH_MIRRORED: &Layout = &[(1, 0, 0), (2, 0, 1)];
const PARTLY_MIRRORED: &Layout = &[(1, 0, 0), (2, 1920, 1), (3, 1920, 0)];

struct Running(bool);

impl ProcessScanner for Running {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        watched.iter().take(usize::from(self.0)).cloned().collect()
    }
}

/// A Mac with a running daemon.
struct Mac {
    controller: ModeController<MacOsDisplayBackend>,
    trigger: Running,
    clock: Instant,
    _state: TempDir,
}

impl Mac {
    fn start(displays: &Layout, restore_mode: RestoreMode) -> Self {
        Self::start_with(displays, restore_mode, &["Display-2", "Display-3"])
    }

    fn start_with(displays: &Layout, restore_mode: RestoreMode, posters: &[&str]) -> Self {
        Self::start_config(Config::default(), displays, restore_mode, posters, true)
    }

    fn start_config(
        mut config: Config,
        displays: &Layout,
        restore_mode: RestoreMode,
        posters: &[&str],
        no_jail: bool,
    ) -> Self {
        with(|desktop| desktop.arrange(displays));
        config.general.poster_outputs =
            PosterOutputsSpec::Outputs(posters.iter().map(|name| name.to_string()).collect());
        config.triggers.processes = vec!["game".into()];
        config.mirror.restore_mode = restore_mode;
        let state = TempDir::new().unwrap();
        let backend = MacOsDisplayBackend::connect_with_host(Some(MacOsHostHandle)).unwrap();
        let path = state.path().join("state.json");
        let mut controller = ModeController::new(config, backend, path, no_jail);
        controller.set_nonblocking_artwork(true);
        let mut trigger = Running(false);
        let clock = Instant::now();
        controller.startup(&mut trigger, clock).unwrap();
        let mut mac = Self {
            controller,
            trigger,
            clock,
            _state: state,
        };
        mac.handle_events();
        mac
    }

    /// What the daemon does with the notifications of the main thread.
    fn handle_events(&mut self) {
        for event in self.controller.backend_mut().drain_session_events() {
            if event == NativeSessionEvent::DisplayChanged {
                let _ = self.controller.notice_layout_change();
                let _ = self.controller.check_artwork_reload(false);
            }
        }
    }

    /// Lets `seconds` pass for the automation, with the daemon looking every two seconds.
    fn wait(&mut self, seconds: u64) {
        for _ in 0..seconds / 2 {
            self.clock += Duration::from_secs(2);
            let _ = self.controller.poll_triggers(&mut self.trigger, self.clock);
            self.handle_events();
            let _ = self
                .controller
                .retry_startup_if_needed(&mut self.trigger, self.clock);
            let _ = self.controller.notice_layout_change();
            let _ = self.controller.check_artwork_reload(false);
        }
    }
}

fn transactions() -> usize {
    with(|desktop| desktop.transactions)
}

/// The position of every display, which for a mirrored one is that of its master.
fn live() -> Vec<i32> {
    let layout = macos::capture_display_snapshot().unwrap();
    layout.placements().iter().map(|p| p.x).collect()
}

fn curtains() -> Vec<(String, i32)> {
    with(|desktop| desktop.curtains.clone())
}

fn curtain(name: &str, x: i32) -> (String, i32) {
    (name.to_string(), x)
}

#[test]
fn a_display_that_drops_out_after_a_mode_change_gets_its_curtain_back() {
    let mut mac = Mac::start(PANEL_AND_TV, RestoreMode::Snapshot);
    mac.controller.set_mode(RequestedMode::Mirror).unwrap();
    mac.controller.set_mode(RequestedMode::Poster).unwrap();
    mac.handle_events();
    assert_eq!(curtains(), [curtain("Display-2", 1920)]);

    with(|desktop| desktop.arrange(&PANEL_AND_TV[..1]));
    mac.handle_events();
    assert!(curtains().is_empty());
    with(|desktop| desktop.arrange(PANEL_AND_TV));
    mac.handle_events();
    assert_eq!(curtains(), [curtain("Display-2", 1920)]);

    // Even without a notification the next look finds it.
    with(|desktop| desktop.arrange(&PANEL_AND_TV[..1]));
    mac.handle_events();
    with(|desktop| desktop.arrange(PANEL_AND_TV));
    with(|desktop| desktop.events.clear());
    mac.wait(2);
    assert_eq!(curtains(), [curtain("Display-2", 1920)]);
}

#[test]
fn a_curtain_that_macos_moved_goes_back_to_its_display() {
    let mut mac = Mac::start(PANEL_AND_TV, RestoreMode::Snapshot);
    with(|desktop| {
        desktop.arrange(&PANEL_AND_TV[..1]);
        desktop.arrange(PANEL_AND_TV);
        desktop.curtains[0].1 = 100;
    });
    mac.handle_events();
    assert_eq!(curtains(), [curtain("Display-2", 1920)]);
}

/// macOS may place displays differently than asked. The notifications of Perdeon's own change must
/// not make it try again, not even with a restore mode that is enforced at any time.
#[test]
fn perdeons_own_changes_do_not_cause_another_one() {
    for restore_mode in [RestoreMode::Snapshot, RestoreMode::Max] {
        for settles_at in [None, Some(-1920)] {
            with(|desktop| desktop.settles_at = settles_at);
            let mut mac = Mac::start(PANEL_AND_TV, restore_mode.clone());
            for mode in [RequestedMode::Mirror, RequestedMode::Poster] {
                mac.controller.set_mode(mode).unwrap();
                let applied = transactions();
                assert!(with(|desktop| !desktop.events.is_empty()));
                mac.wait(6);
                assert_eq!(transactions(), applied, "{restore_mode:?}, {mode:?}");
            }
        }
    }
}

#[test]
fn a_failed_mirror_is_only_repeated_for_the_user_or_other_displays() {
    let mut mac = Mac::start(PANEL_AND_TV, RestoreMode::Snapshot);
    with(|desktop| desktop.ignores_mirror = true);
    mac.trigger.0 = true;
    mac.wait(2);
    let failed = transactions();
    assert!(failed > 0);
    mac.wait(300);
    assert_eq!(transactions(), failed);

    assert!(mac.controller.set_mode(RequestedMode::Mirror).is_err());
    let asked = transactions();
    assert!(asked > failed);
    mac.wait(300);
    assert_eq!(transactions(), asked);

    with(|desktop| {
        desktop.ignores_mirror = false;
        desktop.arrange(THREE_EXTENDED);
    });
    mac.wait(64);
    assert_eq!(live(), [0, 0, 0]);
}

#[test]
fn quitting_from_the_mirror_returns_to_partly_mirrored_displays() {
    // The user mirrors some displays while Perdeon runs ...
    let mut mac = Mac::start(THREE_EXTENDED, RestoreMode::Snapshot);
    with(|desktop| desktop.arrange(PARTLY_MIRRORED));
    mac.handle_events();
    mac.controller.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(live(), [0, 0, 0]);
    mac.controller.shutdown();
    assert_eq!(live(), [0, 0, 1920]);

    // ... or had done so before it started.
    let mut mac = Mac::start(PARTLY_MIRRORED, RestoreMode::Snapshot);
    assert!(!live()[1..].contains(&0));
    mac.controller.set_mode(RequestedMode::Mirror).unwrap();
    mac.controller.shutdown();
    assert_eq!(live(), [0, 0, 1920]);
}

#[test]
fn a_failed_mirror_does_not_keep_mirrored_displays_from_coming_back_on_quit() {
    let mut mac = Mac::start(BOTH_MIRRORED, RestoreMode::Snapshot);
    assert_eq!(live(), [0, 1920]);

    with(|desktop| desktop.ignores_mirror = true);
    mac.trigger.0 = true;
    mac.wait(4);
    assert_eq!(live(), [0, 1920]);
    with(|desktop| desktop.ignores_mirror = false);
    mac.trigger.0 = false;
    mac.wait(60);

    assert!(mac.controller.shutdown());
    assert_eq!(live(), [0, 0]);
}

/// The user mirrors the panel to a projector on purpose, and only Display-3 shows a poster.
#[test]
fn a_mirror_leaves_working_displays_mirrored_that_the_user_has_mirrored() {
    let mut mac = Mac::start_with(PARTLY_MIRRORED, RestoreMode::Snapshot, &["Display-3"]);
    assert_eq!(live(), [0, 0, 1920]);
    mac.trigger.0 = true;
    mac.wait(4);
    assert_eq!(live(), [0, 0, 0]);
    mac.trigger.0 = false;
    mac.wait(60);
    assert_eq!(live(), [0, 0, 1920]);
    assert_eq!(curtains(), [curtain("Display-3", 1920)]);
    mac.controller.shutdown();
    assert_eq!(live(), [0, 0, 1920]);
}

#[test]
fn mirrored_displays_split_at_start_come_back_although_another_display_is_gone() {
    let mut mac = Mac::start(PARTLY_MIRRORED, RestoreMode::Snapshot);
    with(|desktop| desktop.arrange(&THREE_EXTENDED[..2]));
    mac.wait(4);
    assert!(mac.controller.shutdown());
    assert_eq!(live(), [0, 0]);
}

#[test]
fn quitting_from_the_mirror_keeps_displays_mirrored_that_were_so_at_start() {
    let mut mac = Mac::start(BOTH_MIRRORED, RestoreMode::Snapshot);
    mac.controller.set_mode(RequestedMode::Mirror).unwrap();
    assert!(mac.controller.shutdown());
    assert_eq!(live(), [0, 0]);
}

/// Two working displays with the poster on the right of them.
fn start_guarded(guard: PointerGuard, protection: ProtectionMode) -> Mac {
    let mut config = Config::default();
    config.general.pointer_guard = guard;
    config.poster.protection_mode = protection;
    let posters = &["Display-3"];
    let snapshot = RestoreMode::Snapshot;
    Mac::start_config(config, THREE_EXTENDED, snapshot, posters, false)
}

impl Mac {
    /// What keeps the pointer, once the daemon has looked again.
    fn keeper(&mut self) -> JailBackendKind {
        self.controller.backend_mut().poll_pointer_jail();
        let (active, kind, _) = self.controller.backend().jail_status();
        assert_eq!(active, kind != JailBackendKind::Disabled);
        kind
    }
}

#[test]
fn the_pointer_is_kept_without_a_permission_and_only_off_the_posters() {
    for protection in [ProtectionMode::Standard, ProtectionMode::Strict] {
        let mut mac = start_guarded(PointerGuard::default(), protection);
        assert_eq!(mac.keeper(), JailBackendKind::MacOsPointerReturn);
        let allowed = with(|desktop| {
            let order = desktop.pointer.as_ref().unwrap();
            assert!(!order.strict);
            assert_eq!(order.fallback.x, 0);
            order.allowed.iter().map(|r| r.x).collect::<Vec<_>>()
        });
        assert_eq!(allowed, [0, 1920]);

        mac.controller.set_mode(RequestedMode::Mirror).unwrap();
        assert_eq!(mac.keeper(), JailBackendKind::Disabled);
        mac.controller.set_mode(RequestedMode::Poster).unwrap();
        assert_eq!(mac.keeper(), JailBackendKind::MacOsPointerReturn);
        mac.controller.shutdown();
        assert!(with(|desktop| desktop.pointer.is_none()));
    }
}

/// Who has given the permission keeps the strict guard, and losing it, as every new build without a
/// certificate does, does not leave the pointer free.
#[test]
fn the_permission_decides_how_the_pointer_is_kept_unless_the_user_does() {
    use JailBackendKind::{MacOsEventTap, MacOsPointerReturn};
    for (guard, with_permission) in [
        (PointerGuard::Auto, MacOsEventTap),
        (PointerGuard::Strict, MacOsEventTap),
        (PointerGuard::Standard, MacOsPointerReturn),
    ] {
        with(|desktop| desktop.trusted = false);
        let mut mac = start_guarded(guard, ProtectionMode::Strict);
        assert_eq!(mac.keeper(), MacOsPointerReturn, "{guard:?}");
        with(|desktop| desktop.trusted = true);
        assert_eq!(mac.keeper(), with_permission, "{guard:?}");
        with(|desktop| desktop.trusted = false);
        assert_eq!(mac.keeper(), MacOsPointerReturn, "{guard:?}");
        mac.controller.shutdown();
    }
}
