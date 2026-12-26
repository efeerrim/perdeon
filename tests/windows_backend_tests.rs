//! The real Windows backend and mode controller on the display configuration that the unit tests of
//! `perdeon-native` simulate, so no test changes the displays of the machine it runs on.
#![cfg(target_os = "windows")]

use std::sync::MutexGuard;
use std::time::{Duration, Instant};

// The backend is compiled once more here, against this crate instead of the real `perdeon_native`.
extern crate perdeon_native as native;
extern crate self as perdeon_native;

pub use native::*;
pub use perdeon::{config, core, poster};

#[allow(dead_code, unsafe_code)]
#[path = "../crates/perdeon-native/src/win32.rs"]
pub mod win32;
#[allow(dead_code)]
#[path = "../src/platform/windows_backend.rs"]
mod windows_backend;

pub mod platform {
    pub use perdeon::platform::*;

    use perdeon::core::types::ScreenTopology;
    use perdeon_native::{NativeDisplay, NativeRect};

    /// `monitor-2` of the simulation is always `DISPLAY2`, as if Windows never renamed anything.
    pub fn query_monitors_platform() -> anyhow::Result<ScreenTopology> {
        let layout = crate::win32::capture_display_config().map_err(anyhow::Error::msg)?;
        let displays = layout.placements().iter().zip(1..).map(|(shown, id)| {
            let name = shown.display.replace("monitor-", "DISPLAY");
            NativeDisplay {
                id: name.clone(),
                numeric_id: id,
                name,
                connected: true,
                is_primary: id == 1,
                bounds: NativeRect {
                    x: shown.x,
                    y: shown.y,
                    width: shown.width,
                    height: shown.height,
                },
                refresh_hz: f64::from(shown.refresh_mhz) / 1000.0,
                scale_factor: 1.0,
                rotation_degrees: shown.rotation_degrees,
                is_mirrored: false,
            }
        });
        Ok(topology_from_native_displays(displays.collect()))
    }
}

use config::{Config, PosterOutputsSpec};
use core::types::{EffectiveMode, RequestedMode};
use perdeon::modes::ModeController;
use perdeon::triggers::ProcessScanner;
use tempfile::TempDir;
use win32::fake_ccd::{self, Ccd};
use windows_backend::WindowsDisplayBackend;

const ADAPTER: u64 = 0xABCD;
/// Target ID, source ID, horizontal position and refresh rate of the simulated displays.
type Layout = [(u32, u32, i32, u32)];
const PANEL_AND_TV: &Layout = &[(1, 0, 0, 60), (2, 1, 1920, 50)];
const TV_LEFT_OF_PANEL: &Layout = &[(1, 0, 0, 60), (2, 1, -1920, 50)];
const PANEL_ONLY: &Layout = &[(1, 0, 0, 60)];
const THREE_EXTENDED: &Layout = &[(1, 0, 0, 60), (2, 1, 1920, 60), (3, 2, 3840, 60)];
const BOTH_MIRRORED: &Layout = &[(1, 0, 0, 60), (2, 0, 0, 60)];
/// The user duplicates displays 1 and 2 in the Windows settings and extends to display 3.
const PARTLY_MIRRORED: &Layout = &[(1, 0, 0, 60), (2, 0, 0, 60), (3, 2, 1920, 60)];

struct Running(bool);

impl ProcessScanner for Running {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        watched.iter().take(usize::from(self.0)).cloned().collect()
    }
}

/// A computer with a running daemon.
struct Pc {
    controller: ModeController<WindowsDisplayBackend>,
    trigger: Running,
    clock: Instant,
    _state: TempDir,
    _host: MutexGuard<'static, ()>,
}

impl Pc {
    fn start(ccd: Ccd) -> Self {
        Self::start_with(ccd, &["DISPLAY2", "DISPLAY3"])
    }

    fn start_with(ccd: Ccd, posters: &[&str]) -> Self {
        let host = fake_ccd::only_host();
        fake_ccd::install(ccd);
        let mut config = Config::default();
        config.general.poster_outputs =
            PosterOutputsSpec::Outputs(posters.iter().map(|name| name.to_string()).collect());
        config.triggers.processes = vec!["game".into()];
        let state = TempDir::new().unwrap();
        let backend = WindowsDisplayBackend::connect().unwrap();
        let path = state.path().join("state.json");
        let mut controller = ModeController::new(config, backend, path, true);
        controller.set_nonblocking_artwork(true);
        let mut trigger = Running(false);
        let clock = Instant::now();
        controller.startup(&mut trigger, clock).unwrap();
        let mut pc = Self {
            controller,
            trigger,
            clock,
            _state: state,
            _host: host,
        };
        pc.handle_events();
        pc
    }

    /// What the daemon does with the notifications of the window host.
    fn handle_events(&mut self) {
        fake_ccd::deliver_notifications();
        for event in self.controller.backend_mut().drain_session_events() {
            match event {
                NativeSessionEvent::DisplayChanged => {
                    let _ = self.controller.notice_layout_change();
                    let _ = self.controller.check_artwork_reload(false);
                }
                NativeSessionEvent::WokeUp => {
                    let _ = self.controller.on_wake_resume(true);
                }
                _ => {}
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

    fn expect_curtains(&self, wanted: &[(&str, i32)]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let shown = fake_ccd::curtains();
            let shown: Vec<(&str, i32)> = shown.iter().map(|(n, x)| (n.as_str(), *x)).collect();
            if shown == wanted {
                return;
            }
            assert!(Instant::now() < deadline, "{shown:?} instead of {wanted:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn mode_sets() -> usize {
    fake_ccd::with(|ccd| ccd.mode_sets())
}

/// Monitor and position of every display that is on.
fn live() -> Vec<(String, i32)> {
    let layout = win32::capture_display_config().unwrap();
    let placed = layout.placements().iter();
    placed.map(|p| (p.display.clone(), p.x)).collect()
}

fn layout(displays: &Layout) -> Vec<(String, i32)> {
    let placed = displays.iter();
    placed.map(|d| (format!("monitor-{}", d.0), d.2)).collect()
}

fn pc(connected: &[u32], displays: &Layout) -> Ccd {
    Ccd::new(connected, fake_ccd::config(ADAPTER, displays))
}

/// A PC on which displays 1 and 2 are duplicated, but which also knows a fully extended desktop.
fn partly_mirrored_pc() -> Ccd {
    let mut ccd = pc(&[1, 2, 3], PARTLY_MIRRORED);
    ccd.saved_extended = fake_ccd::config(ADAPTER, THREE_EXTENDED);
    ccd
}

#[test]
fn a_switched_off_monitor_does_not_make_automatic_mirroring_flicker() {
    let mut pc = Pc::start(pc(&[1, 2, 3], PANEL_AND_TV));
    pc.trigger.0 = true;
    pc.wait(300);
    assert_eq!(mode_sets(), 0);
    assert_eq!(live(), layout(PANEL_AND_TV));
    pc.expect_curtains(&[("DISPLAY2", 1920)]);

    let err = pc.controller.set_mode(RequestedMode::Mirror).unwrap_err();
    let err = err.to_string();
    assert!(err.starts_with("UNSUPPORTED_CAPABILITY: "), "{err}");
    assert!(err.contains("Monitor 3"), "{err}");
    assert_eq!(mode_sets(), 0);
}

#[test]
fn a_failed_mirror_is_only_repeated_for_the_user_or_other_monitors() {
    let mut pc = Pc::start(pc(&[1, 2], PANEL_AND_TV));
    fake_ccd::with(|ccd| ccd.ignores_topology = true);
    pc.trigger.0 = true;
    pc.wait(2);
    let failed = mode_sets();
    assert!(failed > 0);
    pc.wait(300);
    assert_eq!(mode_sets(), failed);

    let err = pc.controller.set_mode(RequestedMode::Mirror).unwrap_err();
    assert!(err.to_string().contains("did not mirror"), "{err}");
    let asked = mode_sets();
    assert!(asked > failed);
    pc.wait(300);
    assert_eq!(mode_sets(), asked);

    fake_ccd::with(|ccd| {
        ccd.ignores_topology = false;
        ccd.arrange(&[1, 2, 3], THREE_EXTENDED);
    });
    pc.wait(64);
    assert_eq!(pc.controller.effective_mode(), EffectiveMode::Mirror);
    assert!(live().iter().all(|(_, x)| *x == 0));
}

#[test]
fn perdeons_own_changes_do_not_cause_another_one() {
    let mut pc = Pc::start(pc(&[1, 2], PANEL_AND_TV));
    for mode in [RequestedMode::Mirror, RequestedMode::Poster] {
        pc.controller.set_mode(mode).unwrap();
        let applied = mode_sets();
        assert!(fake_ccd::with(|ccd| ccd.notifications) > 0);
        assert!(!pc.controller.notice_layout_change().unwrap());
        pc.wait(20);
        assert_eq!(mode_sets(), applied, "{mode:?}");
    }
}

#[test]
fn a_monitor_that_drops_out_after_a_mode_change_gets_its_curtain_back() {
    let mut pc = Pc::start(pc(&[1, 2], PANEL_AND_TV));
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    pc.handle_events();
    pc.expect_curtains(&[("DISPLAY2", 1920)]);

    fake_ccd::with(|ccd| ccd.arrange(&[1], PANEL_ONLY));
    pc.handle_events();
    pc.expect_curtains(&[]);
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2], PANEL_AND_TV));
    pc.handle_events();
    pc.expect_curtains(&[("DISPLAY2", 1920)]);

    // Even without a notification the next look finds it.
    fake_ccd::with(|ccd| ccd.arrange(&[1], PANEL_ONLY));
    pc.handle_events();
    pc.expect_curtains(&[]);
    fake_ccd::with(|ccd| {
        ccd.arrange(&[1, 2], PANEL_AND_TV);
        ccd.notifications = 0;
    });
    pc.wait(2);
    pc.expect_curtains(&[("DISPLAY2", 1920)]);
}

#[test]
fn a_curtain_that_windows_moved_goes_back_to_its_monitor() {
    let mut pc = Pc::start(pc(&[1, 2], PANEL_AND_TV));
    pc.expect_curtains(&[("DISPLAY2", 1920)]);

    // The monitor drops out and is back before the daemon looks.
    fake_ccd::with(|ccd| {
        ccd.arrange(&[1], PANEL_ONLY);
        ccd.arrange(&[1, 2], PANEL_AND_TV);
    });
    fake_ccd::relocate_curtains(100);
    pc.expect_curtains(&[("DISPLAY2", 100)]);
    pc.handle_events();
    pc.expect_curtains(&[("DISPLAY2", 1920)]);
}

#[test]
fn poster_mode_splits_displays_the_user_had_duplicated_before_mirroring() {
    let mut pc = Pc::start(pc(&[1, 2, 3], THREE_EXTENDED));
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], PARTLY_MIRRORED));
    pc.handle_events();
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    assert!(live().iter().all(|(_, x)| *x == 0));

    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(live(), layout(THREE_EXTENDED));
    pc.expect_curtains(&[("DISPLAY2", 1920), ("DISPLAY3", 3840)]);
}

/// A mirrored PC whose second display has a place that Windows would not choose by itself.
fn mirrored_pc_with_a_guest_monitor() -> Pc {
    let mut pc = Pc::start(pc(&[1, 2], TV_LEFT_OF_PANEL));
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    fake_ccd::with(|ccd| {
        ccd.arrange(&[1, 2, 3], PARTLY_MIRRORED);
        ccd.saved_extended = fake_ccd::config(ADAPTER, THREE_EXTENDED);
    });
    pc.handle_events();
    assert!(live().iter().all(|(_, x)| *x == 0));
    pc
}

#[test]
fn a_monitor_plugged_in_during_a_mirror_gets_a_poster_of_its_own_afterwards() {
    let mut pc = mirrored_pc_with_a_guest_monitor();
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(pc.controller.effective_mode(), EffectiveMode::Poster);
    assert_eq!(live(), layout(THREE_EXTENDED));
}

#[test]
fn a_monitor_plugged_in_during_a_mirror_does_not_replace_the_layout_from_before() {
    let mut pc = mirrored_pc_with_a_guest_monitor();
    fake_ccd::with(|ccd| {
        ccd.arrange(&[1, 2], BOTH_MIRRORED);
        ccd.saved_extended = fake_ccd::config(ADAPTER, PANEL_AND_TV);
    });
    pc.handle_events();

    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(live(), layout(TV_LEFT_OF_PANEL));
}

#[test]
fn partly_duplicated_displays_split_at_start_are_duplicated_again_on_quit() {
    let mut pc = Pc::start(partly_mirrored_pc());
    assert_eq!(live(), layout(THREE_EXTENDED));
    pc.controller.shutdown();
    assert_eq!(live(), layout(PARTLY_MIRRORED));
}

#[test]
fn quitting_from_the_mirror_returns_to_partly_duplicated_displays() {
    let mut pc = Pc::start(pc(&[1, 2, 3], THREE_EXTENDED));
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], PARTLY_MIRRORED));
    pc.handle_events();
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    pc.controller.shutdown();
    assert_eq!(live(), layout(PARTLY_MIRRORED));
}

/// The user duplicates the panel to a projector on purpose, and only DISPLAY3 shows a poster.
#[test]
fn a_mirror_leaves_a_duplicate_between_working_displays_alone() {
    // Windows may or may not know a layout in which all three are apart.
    for saved in [THREE_EXTENDED, PARTLY_MIRRORED] {
        let mut ccd = pc(&[1, 2, 3], PARTLY_MIRRORED);
        ccd.saved_extended = fake_ccd::config(ADAPTER, saved);
        let mut pc = Pc::start_with(ccd, &["DISPLAY3"]);
        assert_eq!(live(), layout(PARTLY_MIRRORED));

        pc.trigger.0 = true;
        pc.wait(4);
        assert!(live().iter().all(|(_, x)| *x == 0));
        pc.trigger.0 = false;
        pc.wait(60);
        assert_eq!(pc.controller.effective_mode(), EffectiveMode::Poster);
        assert_eq!(live(), layout(PARTLY_MIRRORED));
        pc.expect_curtains(&[("DISPLAY3", 1920)]);

        pc.controller.shutdown();
        assert_eq!(live(), layout(PARTLY_MIRRORED));
    }
}

#[test]
fn a_mirror_that_has_already_ended_is_not_ended_once_more() {
    let mut ccd = pc(&[1, 2, 3], PARTLY_MIRRORED);
    ccd.saved_extended = fake_ccd::config(ADAPTER, THREE_EXTENDED);
    let mut pc = Pc::start_with(ccd, &["DISPLAY3"]);
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    // The user does it in the Windows settings, and the daemon has not noticed yet.
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], PARTLY_MIRRORED));
    let applied = mode_sets();
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(mode_sets(), applied);
    assert_eq!(live(), layout(PARTLY_MIRRORED));
    pc.expect_curtains(&[("DISPLAY3", 1920)]);
}

#[test]
fn a_locked_session_does_not_make_perdeon_forget_a_duplicate_between_working_displays() {
    let mut ccd = pc(&[1, 2, 3], PARTLY_MIRRORED);
    ccd.saved_extended = fake_ccd::config(ADAPTER, THREE_EXTENDED);
    let mut pc = Pc::start_with(ccd, &["DISPLAY3"]);
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    fake_ccd::with(|ccd| ccd.locked = true);
    assert!(pc.controller.set_mode(RequestedMode::Poster).is_err());
    fake_ccd::with(|ccd| ccd.locked = false);
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(live(), layout(PARTLY_MIRRORED));
}

#[test]
fn a_poster_display_is_separated_from_a_duplicate_between_working_displays() {
    let mut pc = Pc::start_with(pc(&[1, 2, 3], PARTLY_MIRRORED), &["DISPLAY3"]);
    // The user presses Win+P, so there is no restore point when Perdeon ends the mirror.
    let everything: &Layout = &[(1, 0, 0, 60), (2, 0, 0, 60), (3, 0, 0, 60)];
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], everything));
    pc.handle_events();
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(pc.controller.effective_mode(), EffectiveMode::Poster);
    assert_eq!(live(), layout(PARTLY_MIRRORED));
    pc.expect_curtains(&[("DISPLAY3", 1920)]);

    let applied = mode_sets();
    pc.controller.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(mode_sets(), applied);
}

#[test]
fn a_failed_mirror_does_not_keep_duplicated_displays_from_coming_back_on_quit() {
    let mut ccd = pc(&[1, 2], BOTH_MIRRORED);
    ccd.saved_extended = fake_ccd::config(ADAPTER, PANEL_AND_TV);
    let mut pc = Pc::start(ccd);
    assert_eq!(live(), layout(PANEL_AND_TV));

    fake_ccd::with(|ccd| ccd.ignores_topology = true);
    pc.trigger.0 = true;
    pc.wait(4);
    assert_eq!(live(), layout(PANEL_AND_TV));
    fake_ccd::with(|ccd| ccd.ignores_topology = false);
    pc.trigger.0 = false;
    pc.wait(60);

    assert!(pc.controller.shutdown());
    assert_eq!(live(), layout(BOTH_MIRRORED));
}

#[test]
fn partly_duplicated_displays_survive_a_restart_after_quitting_from_the_mirror() {
    let mut pc = Pc::start(pc(&[1, 2, 3], THREE_EXTENDED));
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], PARTLY_MIRRORED));
    pc.handle_events();
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    pc.controller.shutdown();
    fake_ccd::with(Ccd::restart);
    assert_eq!(live(), layout(PARTLY_MIRRORED));
}

#[test]
fn a_duplicate_split_at_start_comes_back_although_another_display_is_gone() {
    let mut pc = Pc::start(partly_mirrored_pc());
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2], &THREE_EXTENDED[..2]));
    pc.wait(4);
    assert!(pc.controller.shutdown());
    assert_eq!(live(), layout(BOTH_MIRRORED));
}

#[test]
fn quitting_from_the_mirror_keeps_displays_duplicated_that_were_so_at_start() {
    let mut ccd = pc(&[1, 2], BOTH_MIRRORED);
    ccd.saved_extended = fake_ccd::config(ADAPTER, PANEL_AND_TV);
    let mut pc = Pc::start(ccd);
    pc.controller.set_mode(RequestedMode::Mirror).unwrap();
    assert!(pc.controller.shutdown());
    assert_eq!(live(), layout(BOTH_MIRRORED));
}

#[test]
fn a_game_that_changes_the_refresh_rate_does_not_keep_a_duplicate_from_coming_back() {
    let mut pc = Pc::start(partly_mirrored_pc());
    let in_game: &Layout = &[(1, 0, 0, 50), (2, 1, 1920, 60), (3, 2, 3840, 60)];
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], in_game));
    pc.wait(20);
    fake_ccd::with(|ccd| ccd.arrange(&[1, 2, 3], THREE_EXTENDED));
    pc.wait(20);
    assert!(pc.controller.shutdown());
    assert_eq!(live(), layout(PARTLY_MIRRORED));
}
