//! Short sequences of everyday events that used to end with a poster on the main monitor, a layout
//! that did not come back, or a status that was not true. Reviewers or the model test in
//! `rc_layout_model_tests.rs` found them.

mod layout_harness;

use std::time::{Duration, Instant};

use layout_harness::*;
use perdeon::core::backend::DisplayBackend;
use perdeon::core::types::{ControlMode, EffectiveMode, Rect, RequestedMode, ScreenTopology};
use perdeon::state::save_state;

const AUTO: RequestedMode = RequestedMode::Auto;
const MIRROR: RequestedMode = RequestedMode::Mirror;
const POSTER: RequestedMode = RequestedMode::Poster;
const MAIN: Rect = Rect::new(0, 0, 1920, 1080);
const TV_RIGHT: Rect = Rect::new(1920, 0, 3840, 2160);
const PRIMARY_NAMED: &str = "[general]\nprimary = \"DP-1\"\n";
const TV_NAMED: &str = "[general]\nposter_outputs = [\"HDMI-1\"]\n";
/// Longer than anybody waits for an answer of the desktop.
const LATER: Duration = Duration::from_secs(60);

/// An X server: what a plan leaves out goes off. Nothing waits for real.
fn x11(mut fake: Fake) -> Fake {
    fake.switches_off_others = true;
    fake.clock = Some(Instant::now());
    fake
}

/// The main monitor of a PC and a TV.
fn pair() -> Fake {
    Fake::new(vec![
        output(1, "DP-1", &[(FHD, 60.0), (HD, 60.0)], Some((0, 0))),
        output(2, "HDMI-1", &[(UHD, 60.0), (FHD, 60.0)], Some((1920, 0))),
    ])
}

/// The same with a connector that is still free.
fn pair_and_free_connector() -> Fake {
    let mut fake = pair();
    let mut third = output(3, "DP-3", &[(HD, 60.0)], None);
    third.connected = false;
    fake.topology.outputs.push(third);
    fake
}

/// A laptop with a closed lid: the panel is off and still marked as primary.
fn closed_laptop() -> Fake {
    let mut fake = Fake::new(vec![
        output(1, "eDP-1", &[(FHD, 60.0)], None),
        output(2, "HDMI-1", &[(FHD, 60.0)], Some((0, 0))),
        output(3, "DP-3", &[(HD, 60.0)], Some((1920, 0))),
    ]);
    fake.out("eDP-1").is_primary = true;
    fake
}

/// What the display server reports. The reaction may fail.
fn event(d: &mut Daemon, change: impl FnOnce(&mut Fake)) {
    change(d.server());
    let _ = d.ctrl.on_topology_changed();
}

fn wait(d: &mut Daemon, time: Duration) {
    d.server().pause(time);
}

fn housekeeping(d: &mut Daemon) {
    let now = d.ctrl.backend().now();
    let _ = d.ctrl.retry_startup_if_needed(&mut idle(), now);
}

fn restart(d: Daemon, config: &str) -> Daemon {
    let mut d = d.crash_and_restart(config);
    let now = d.ctrl.backend().now();
    let _ = d.ctrl.startup(&mut idle(), now);
    d
}

fn unplug(f: &mut Fake, name: &str) {
    f.switch_off(name);
    f.out(name).connected = false;
}

fn area(d: &Daemon, name: &str) -> Option<Rect> {
    d.ctrl.backend().area(name)
}

fn marked(d: &Daemon) -> Option<&str> {
    let mut outputs = d.ctrl.backend().topology.outputs.iter();
    outputs.find(|o| o.is_primary).map(|o| o.name.as_str())
}

fn covered(d: &Daemon) -> Vec<&str> {
    d.ctrl.backend().covered()
}

fn problem(d: &Daemon) -> Option<String> {
    d.ctrl.status(d.ctrl.backend().now()).poster_error
}

fn mode(d: &Daemon) -> (EffectiveMode, ControlMode) {
    (d.ctrl.effective_mode(), d.ctrl.control_mode())
}

fn topology(d: &Daemon) -> &ScreenTopology {
    &d.ctrl.backend().topology
}

// --- The main monitor --------------------------------------------------------------------------------

#[test]
fn the_configured_main_monitor_may_come_back_switched_off() {
    let mut d = Daemon::start_with(x11(pair_and_free_connector()), PRIMARY_NAMED);
    event(&mut d, |f| unplug(f, "DP-1"));
    event(&mut d, |f| f.out("DP-1").connected = true);
    event(&mut d, |f| f.arrange("DP-1", 0, (0, 0))); // the desktop is a little slower
    assert_eq!(covered(&d), ["HDMI-1"]);

    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(area(&d, "HDMI-1"), Some(MAIN));
    d.ctrl.set_mode(POSTER).unwrap();
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(area(&d, "DP-1"), Some(MAIN));
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "DP-1"), Some(MAIN));
}

#[test]
fn a_panel_opened_after_the_start_is_the_configured_main_monitor() {
    let config = "[general]\nprimary = \"eDP-1\"\n";
    let mut d = Daemon::start_with(x11(closed_laptop()), config);
    d.externally(|f| f.arrange("eDP-1", 0, (3200, 0)));
    d.ctrl.set_mode(MIRROR).unwrap();
    for output in &topology(&d).outputs {
        assert_eq!(output.geometry.map(|r| (r.x, r.y)), Some((0, 0)));
    }
    assert!(d.ctrl.shutdown());
    assert!(area(&d, "eDP-1").is_some());
}

#[test]
fn a_main_monitor_that_comes_back_switched_off_does_not_get_the_poster() {
    let mut d = Daemon::start(x11(pair()));
    d.externally(|f| unplug(f, "DP-1"));
    d.externally(|f| f.out("DP-1").connected = true);
    for _ in 0..2 {
        assert_eq!((covered(&d), marked(&d)), (vec!["HDMI-1"], Some("DP-1")));
        assert_eq!(d.ctrl.backend().jail, area(&d, "DP-1"));
        d.ctrl.on_topology_changed().unwrap(); // Perdeon's own change
    }
}

#[test]
fn an_unplugged_main_monitor_keeps_the_primary_flag() {
    let mut d = Daemon::start(x11(pair_and_free_connector()));
    d.externally(|f| f.unplug("DP-1"));
    d.externally(|f| f.out("DP-3").connected = true);
    assert!(d.ctrl.shutdown());
    assert_eq!(marked(&d), Some("DP-1"));
}

#[test]
fn quit_does_not_give_the_flag_to_a_closed_panel_that_is_gone() {
    let config = "[general]\nprimary = \"eDP-1\"\n";
    let mut d = Daemon::start_with(x11(closed_laptop()), config);
    d.ctrl.set_mode(MIRROR).unwrap();
    // It is unplugged, and the desktop chooses another one.
    event(&mut d, |f| {
        f.out("eDP-1").connected = false;
        f.out("eDP-1").is_primary = false;
        f.out("HDMI-1").is_primary = true;
    });
    assert!(d.ctrl.shutdown());
    assert_eq!(marked(&d), Some("HDMI-1"));
}

#[test]
fn a_crash_does_not_invent_a_primary_flag() {
    let mut fake = x11(pair());
    fake.out("DP-1").is_primary = false;
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    // Older versions only save the layout of poster mode, with the main monitor as the primary.
    let mut saved = d.saved();
    saved.original = None;
    assert!(
        saved
            .snapshot
            .as_ref()
            .unwrap()
            .find("DP-1")
            .unwrap()
            .is_primary
    );
    save_state(&d.state, &saved).unwrap();
    let mut d = restart(d, "");
    assert_eq!(covered(&d), ["HDMI-1"]);
    assert!(d.ctrl.shutdown());
    assert_eq!(marked(&d), None);
}

#[test]
fn after_a_crash_the_poster_is_not_on_the_monitor_that_stood_in() {
    let mut d = Daemon::start(x11(pair()));
    d.externally(|f| f.switch_off("DP-1"));
    // The panel is behind a closed lid now, and the TV is what the user looks at.
    let mut d = restart(d, "");
    for _ in 0..2 {
        assert_eq!(covered(&d), ["DP-1"]);
        d.ctrl.on_topology_changed().unwrap();
    }
}

/// A laptop on a display server that marks no primary, docked with a closed lid.
fn docked_with_closed_lid() -> Daemon {
    let mut fake = x11(closed_laptop());
    unplug(&mut fake, "DP-3");
    fake.out("eDP-1").is_primary = false;
    Daemon::start(fake)
}

#[test]
fn a_panel_plugged_in_after_start_does_not_take_over_on_crash() {
    let mut fake = x11(closed_laptop());
    unplug(&mut fake, "DP-3");
    unplug(&mut fake, "eDP-1");
    fake.out("eDP-1").is_primary = false;
    let mut d = Daemon::start(fake);
    event(&mut d, |f| f.out("eDP-1").connected = true);
    wait(&mut d, LATER);
    assert_eq!(covered(&d), ["eDP-1"]);
    // The user moved the outputs just before a crash, before a layout event arrived.
    d.server().arrange("eDP-1", 0, (0, 0));
    d.server().arrange("HDMI-1", 0, (1920, 0));
    let d = restart(d, "");
    assert_eq!(covered(&d), ["eDP-1"]);
}

#[test]
fn a_panel_resolution_change_on_the_same_desk_keeps_the_poster_on_the_panel() {
    let mut fake = x11(closed_laptop());
    unplug(&mut fake, "DP-3");
    *fake.out("eDP-1") = output(1, "eDP-1", &[(FHD, 60.), (HD, 60.)], None);
    let mut d = Daemon::start(fake);
    d.server().arrange("eDP-1", 1, (1920, 0));
    let d = restart(d, "");
    assert_eq!(covered(&d), ["eDP-1"]);
}

#[test]
fn a_dock_that_moved_and_a_replacement_on_its_port_are_distinct() {
    for (after, expected) in [
        (Some("desk"), "eDP-1"),
        (Some("projector"), "HDMI-1"),
        (None, "HDMI-1"),
    ] {
        let mut fake = x11(closed_laptop());
        unplug(&mut fake, "DP-3");
        fake.out("eDP-1").is_primary = false;
        fake.monitor_ids.insert("HDMI-1".into(), "desk".into());
        let mut d = Daemon::start(fake);
        d.server().arrange("eDP-1", 0, (0, 0));
        d.server().arrange("HDMI-1", 0, (1920, 0));
        d.server().monitor_ids.clear();
        if let Some(id) = after {
            d.server().monitor_ids.insert("HDMI-1".into(), id.into());
        }
        let d = restart(d, "");
        assert_eq!(covered(&d), [expected]);
        assert_eq!(
            d.ctrl.status(d.ctrl.backend().now()).review_primary,
            expected == "HDMI-1"
        );
    }
}

#[test]
fn a_projector_is_not_the_main_monitor_because_a_desk_monitor_was() {
    let mut d = docked_with_closed_lid();
    d.server().arrange("eDP-1", 0, (0, 0));
    d.server().arrange("HDMI-1", 0, (1920, 0));
    let d = restart(d, "");
    assert_eq!(covered(&d), ["HDMI-1"]);
    assert!(d.ctrl.status(d.ctrl.backend().now()).review_primary);
}

#[test]
fn a_crash_with_a_closed_lid_leaves_the_main_monitor_alone() {
    let d = restart(docked_with_closed_lid(), "");
    assert_eq!(covered(&d), ["eDP-1"]);
}

#[test]
fn a_projector_plugged_in_after_the_start_is_not_the_main_monitor_either() {
    let mut d = docked_with_closed_lid();
    unplug(d.server(), "HDMI-1");
    d.server().arrange("eDP-1", 0, (0, 0));
    let mut d = restart(d, "");
    event(&mut d, |f| {
        f.out("HDMI-1").connected = true;
        f.arrange("HDMI-1", 0, (1920, 0));
    });
    assert_eq!(covered(&d), ["HDMI-1"]);
}

#[test]
fn a_crash_does_not_put_the_poster_on_a_main_monitor_that_was_away() {
    let mut d = Daemon::start(x11(pair()));
    d.externally(|f| unplug(f, "DP-1"));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.out("DP-1").connected = true);
    let d = restart(d, "");
    assert_eq!((covered(&d), marked(&d)), (vec!["HDMI-1"], Some("DP-1")));
}

#[test]
fn a_main_monitor_known_by_name_survives_a_crash_and_a_move() {
    let mut fake = pair();
    fake.primary_is_guessed = true;
    let mut d = Daemon::start(fake);
    // The user moves the TV to the left, and Perdeon dies before it has seen that.
    d.server().arrange("HDMI-1", 0, (0, 0));
    d.server().arrange("DP-1", 0, (3840, 0));
    d.server().out("DP-1").is_primary = false;
    d.server().out("HDMI-1").is_primary = true;
    let d = restart(d, "");
    assert_eq!(covered(&d), ["HDMI-1"]);
}

// --- Quitting puts back what Perdeon has changed, and nothing else --------------------------------------

#[test]
fn a_panel_opened_during_a_mirror_stays_on_after_quit() {
    let mut fake = x11(closed_laptop());
    fake.arrange("eDP-1", 0, (3200, 0));
    let mut d = Daemon::start(fake);
    d.externally(|f| f.switch_off("eDP-1"));
    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(area(&d, "eDP-1"), None);
    wait(&mut d, LATER);
    d.externally(|f| f.arrange("eDP-1", 0, (3200, 0)));
    d.ctrl.set_mode(POSTER).unwrap();
    assert!(d.ctrl.shutdown());
    assert!(area(&d, "eDP-1").is_some());
}

#[test]
fn quit_does_not_put_a_returned_monitor_on_top_of_another() {
    let mut d = Daemon::start(x11(pair_and_free_connector()));
    d.externally(|f| unplug(f, "HDMI-1"));
    d.externally(|f| {
        f.out("DP-3").connected = true;
        f.arrange("DP-3", 0, (1920, 0));
    });
    d.externally(|f| f.out("HDMI-1").connected = true);
    assert!(area(&d, "HDMI-1").is_some());
    assert!(d.ctrl.shutdown());
    assert!(!topology(&d).has_overlapping_outputs());
}

#[test]
fn an_output_that_joined_the_mirror_is_extended_on_quit_even_if_another_one_left() {
    let mut fake = x11(pair_and_free_connector());
    unplug(&mut fake, "HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.out("HDMI-1").connected = true);
    d.externally(|f| f.out("DP-3").connected = true);
    d.externally(|f| unplug(f, "HDMI-1"));
    assert!(topology(&d).has_overlapping_outputs());
    assert!(d.ctrl.shutdown());
    assert!(!topology(&d).has_overlapping_outputs());
}

#[test]
fn a_replugged_output_that_is_already_on_stays_on_after_quit() {
    let mut fake = x11(pair_and_free_connector());
    fake.out("DP-3").connected = true;
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    assert_eq!(covered(&d), ["HDMI-1", "DP-3"]);
    d.externally(|f| unplug(f, "HDMI-1"));
    d.externally(|f| {
        f.out("HDMI-1").connected = true;
        f.arrange("HDMI-1", 0, (1920, 0));
    });
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), Some(TV_RIGHT));
    assert_eq!(
        area(&d, "DP-3"),
        None,
        "nobody but Perdeon has switched it on"
    );
}

#[test]
fn the_only_monitor_is_still_on_after_it_was_replugged() {
    let mut fake = x11(pair());
    unplug(&mut fake, "HDMI-1");
    let mut d = Daemon::start(fake);
    event(&mut d, |f| unplug(f, "DP-1"));
    event(&mut d, |f| {
        f.out("HDMI-1").connected = true;
        f.arrange("HDMI-1", 0, (0, 0));
    });
    event(&mut d, |f| f.out("DP-1").connected = true);
    assert!(area(&d, "DP-1").is_some());
    assert!(d.ctrl.shutdown());
    assert!(area(&d, "DP-1").is_some());
}

#[test]
fn a_monitor_that_is_gone_does_not_count_as_a_screen_that_is_on() {
    let mut d = Daemon::start_with(x11(pair_and_free_connector()), PRIMARY_NAMED);
    event(&mut d, |f| f.switch_off("DP-1"));
    event(&mut d, |f| {
        f.out("DP-3").connected = true;
        f.out("HDMI-1").connected = false; // X keeps it running
    });
    assert!(area(&d, "DP-1").is_some() && area(&d, "DP-3").is_some());
}

#[test]
fn quit_keeps_a_new_monitor_on_and_switches_the_others_off_again() {
    let mut fake = x11(pair_and_free_connector());
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.switch_off("DP-1"));
    wait(&mut d, LATER);
    d.externally(|f| {
        f.out("DP-3").connected = true;
        f.arrange("DP-3", 0, (1920, 0));
    });
    assert!(d.ctrl.shutdown());
    assert!(area(&d, "DP-3").is_some());
    assert_eq!((area(&d, "DP-1"), area(&d, "HDMI-1")), (None, None));
}

#[test]
fn a_quit_without_anything_to_go_back_to_succeeds() {
    let mut fake = x11(pair());
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    assert_eq!(covered(&d), ["HDMI-1"]);
    event(&mut d, |f| unplug(f, "DP-1"));
    assert!(d.ctrl.shutdown());
    assert!(area(&d, "HDMI-1").is_some());
}

#[test]
fn an_output_replugged_during_a_game_stays_on_after_quit() {
    let mut fake = x11(pair());
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    let extended = d.server().layout();
    d.externally(|f| {
        f.arrange("DP-1", 1, (0, 0));
        f.arrange("HDMI-1", 0, (1280, 0));
    });
    d.externally(|f| unplug(f, "HDMI-1"));
    d.externally(|f| f.arrange("DP-1", 0, (0, 0)));
    d.externally(|f| {
        f.out("HDMI-1").connected = true;
        f.arrange("HDMI-1", 0, (0, 1080));
    });
    assert_eq!(d.server().layout(), extended);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_main_monitor_whose_place_was_taken_keeps_the_flag_after_quit() {
    let mut fake = x11(pair_and_free_connector());
    fake.out("DP-3").connected = true;
    fake.arrange("HDMI-1", 0, (0, 0));
    fake.arrange("DP-3", 0, (0, 0));
    fake.switch_off("DP-1");
    let mut d = Daemon::start_with(fake, PRIMARY_NAMED);
    event(&mut d, |f| unplug(f, "DP-1"));
    event(&mut d, |f| {
        f.out("DP-1").connected = true;
        f.arrange("DP-1", 0, (0, 0));
    });
    assert_eq!(covered(&d), ["HDMI-1", "DP-3"]);
    assert!(d.ctrl.shutdown());
    assert_eq!(marked(&d), Some("DP-1"));
}

#[test]
fn a_game_that_changes_the_mode_for_a_while_does_not_keep_an_output_on() {
    let mut fake = x11(pair());
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    let settled = d.server().external_changes;
    d.externally(|f| f.arrange("DP-1", 1, (0, 0)));
    d.externally(|f| f.arrange("DP-1", 0, (0, 0)));
    assert_eq!(d.server().external_changes, settled);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), None);
}

#[test]
fn a_game_that_ends_during_a_mirror_leaves_its_mode_nowhere() {
    for back_to_poster in [true, false] {
        let mut d = Daemon::start(x11(pair()));
        event(&mut d, |f| f.arrange("DP-1", 1, (0, 0)));
        d.ctrl.set_mode(MIRROR).unwrap();
        event(&mut d, |f| f.arrange("DP-1", 0, (0, 0)));
        assert_eq!(mode(&d).0, EffectiveMode::Mirror);
        if back_to_poster {
            d.ctrl.set_mode(POSTER).unwrap();
            assert_eq!(area(&d, "DP-1"), Some(MAIN));
        }
        assert!(d.ctrl.shutdown());
        assert_eq!(
            (area(&d, "DP-1"), area(&d, "HDMI-1")),
            (Some(MAIN), Some(TV_RIGHT))
        );
    }
}

#[test]
fn a_mode_the_user_has_chosen_before_a_mirror_stays() {
    let mut d = Daemon::start(x11(pair()));
    event(&mut d, |f| f.arrange("DP-1", 1, (0, 0)));
    let chosen = area(&d, "DP-1");
    assert_ne!(chosen, Some(MAIN));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(area(&d, "DP-1"), chosen);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "DP-1"), chosen);
}

#[test]
fn a_quit_that_worked_is_told_to_the_backend() {
    // Windows and macOS would undo the mirror once more, which is wrong if the user had one before.
    let mut d = Daemon::start(x11(pair()));
    d.ctrl.set_mode(MIRROR).unwrap();
    let told = d.server().external_changes;
    d.server().refuse = true;
    assert!(!d.ctrl.shutdown());
    assert_eq!(d.server().external_changes, told);
    d.server().refuse = false;
    assert!(d.ctrl.shutdown());
    assert_eq!(d.server().external_changes, told + 1);
}

// --- Mirrors, and what the user or the desktop does to them ---------------------------------------------

/// Requests a mirror that the display server shows only after it was reported as failed.
fn late_mirror() -> Daemon {
    let mut d = Daemon::start(x11(pair()));
    d.server().lag_next = Some(Duration::from_millis(2500));
    d.ctrl.set_mode(MIRROR).unwrap_err();
    wait(&mut d, Duration::from_secs(2));
    d.server().catch_up();
    assert_eq!(area(&d, "HDMI-1"), Some(MAIN));
    d
}

#[test]
fn a_late_mirror_that_the_next_request_sees_first_is_undone_on_quit() {
    let mut d = late_mirror();
    d.ctrl.set_mode(MIRROR).unwrap();
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_late_mirror_that_the_automation_sees_first_is_undone_on_quit() {
    let mut d = late_mirror();
    let now = d.ctrl.backend().now();
    let mut meeting = Processes(vec!["meeting".into()]);
    let _ = d.ctrl.poll_triggers(&mut meeting, now);
    assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Mirror);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_late_mirror_of_the_other_monitors_is_perdeons_as_well() {
    let mut fake = x11(pair_and_free_connector());
    fake.out("DP-3").connected = true;
    fake.arrange("DP-3", 0, (5760, 0));
    let mut d = Daemon::start_with(fake, PRIMARY_NAMED);
    d.externally(|f| f.switch_off("DP-1"));
    d.server().lag_next = Some(Duration::from_millis(2500));
    d.ctrl.set_mode(MIRROR).unwrap_err();
    wait(&mut d, Duration::from_secs(2));
    event(&mut d, |f| f.catch_up());
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    wait(&mut d, LATER);
    assert!(d.ctrl.shutdown());
    assert!(!topology(&d).has_overlapping_outputs());
}

#[test]
fn a_mirror_that_is_only_shown_just_before_quit_is_undone() {
    let mut d = late_mirror();
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_resume_that_nobody_announced_does_not_end_the_mirror() {
    // Linux only says that it goes to sleep if there is something to do before.
    let mut d = Daemon::start_with(x11(pair()), "[general]\nposter_on_sleep = false\n");
    d.ctrl.set_mode(MIRROR).unwrap();
    wait(&mut d, LATER);
    d.server().arrange("HDMI-1", 0, (1920, 0));
    d.ctrl.on_resumed();
    d.ctrl.on_wake_resume(true).unwrap();
    assert_eq!(area(&d, "HDMI-1"), Some(MAIN));
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
}

#[test]
fn a_look_that_fails_does_not_repeat_the_mirror() {
    let mut d = Daemon::start(x11(pair_and_free_connector()));
    d.externally(|f| {
        f.out("DP-3").connected = true;
        f.arrange("DP-3", 0, (5760, 0));
    });
    d.ctrl.set_mode(MIRROR).unwrap();
    wait(&mut d, LATER);
    d.externally(|f| f.arrange("DP-3", 0, (1920, 0))); // the user takes one out of the mirror
    let settled = (d.server().layout(), d.server().attempts);
    event(&mut d, |f| f.fail_queries = 1);
    wait(&mut d, LATER);
    housekeeping(&mut d);
    assert_eq!((d.server().layout(), d.server().attempts), settled);
    assert_eq!(problem(&d), None);
}

#[test]
fn an_output_that_stays_off_in_a_mirror_is_reported_and_mirrored_later() {
    let mut fake = x11(pair());
    unplug(&mut fake, "HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    // The display server accepts the mirror, and the TV does not come on.
    d.externally(|f| {
        f.ignore_next = 1;
        f.out("HDMI-1").connected = true;
    });
    assert_eq!(area(&d, "HDMI-1"), None);
    assert!(problem(&d).is_some_and(|p| p.contains("HDMI-1")));
    wait(&mut d, LATER);
    housekeeping(&mut d);
    assert_eq!((area(&d, "HDMI-1"), problem(&d)), (Some(MAIN), None));
}

#[test]
fn poster_mode_can_be_requested_right_after_the_user_ended_the_mirror() {
    let mut d = Daemon::start(x11(pair()));
    d.ctrl.set_mode(MIRROR).unwrap();
    wait(&mut d, LATER);
    // He extends the outputs, and nobody has looked yet.
    d.server().arrange("HDMI-1", 0, (0, 1080));
    let below = area(&d, "HDMI-1");
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(
        (area(&d, "HDMI-1"), covered(&d)),
        (below, vec!["HDMI-1"]),
        "the layout is already the one they want"
    );
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), below);
}

#[test]
fn marking_another_primary_does_not_end_a_mirror_without_the_configured_one() {
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    d.ctrl.set_mode(MIRROR).unwrap();
    event(&mut d, |f| unplug(f, "DP-1"));
    wait(&mut d, LATER);
    event(&mut d, |f| {
        f.out("DP-1").is_primary = false;
        f.out("HDMI-1").is_primary = true;
    });
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
}

#[test]
fn an_output_a_refused_request_has_seen_first_is_mirrored_later() {
    for request in [MIRROR, POSTER] {
        let mut d = Daemon::start(x11(pair_and_free_connector()));
        d.ctrl.set_mode(MIRROR).unwrap();
        d.server().out("DP-3").connected = true;
        d.server().fail_next = 1;
        d.ctrl.set_mode(request).unwrap_err();
        assert!(problem(&d).is_some());
        d.ctrl.on_topology_changed().unwrap(); // no news any more
        wait(&mut d, LATER);
        housekeeping(&mut d);
        let place = area(&d, "DP-3").map(|r| (r.x, r.y));
        assert_eq!((place, problem(&d)), (Some((0, 0)), None));
    }
}

#[test]
fn a_late_extension_is_noticed_even_if_the_reaction_to_it_failed() {
    let mut d = Daemon::start(x11(pair()));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().lag_next = Some(Duration::from_millis(3500));
    d.ctrl.set_mode(POSTER).unwrap_err();
    wait(&mut d, Duration::from_secs(1));
    d.server().fail_next = 4;
    for _ in 0..60 {
        wait(&mut d, Duration::from_millis(500));
        event(&mut d, |f| f.catch_up());
        housekeeping(&mut d);
    }
    let mirrored = area(&d, "HDMI-1").map(|r| (r.x, r.y)) == Some((0, 0));
    assert_eq!(mirrored, mode(&d).0 == EffectiveMode::Mirror);
}

#[test]
fn an_output_that_came_while_the_mirror_had_no_main_monitor_gets_its_place() {
    let mut fake = x11(pair());
    unplug(&mut fake, "HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    // X keeps an unplugged output running, but nobody sees anything there.
    event(&mut d, |f| f.out("DP-1").connected = false);
    event(&mut d, |f| f.out("HDMI-1").connected = true);
    d.ctrl.set_mode(AUTO).unwrap();
    event(&mut d, |f| f.out("DP-1").connected = true);
    assert_eq!(covered(&d), ["HDMI-1"]);
}

#[test]
fn status_names_the_main_monitor_even_if_the_mirror_cannot_follow() {
    let mut d = Daemon::start(x11(pair()));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| unplug(f, "DP-1"));
    event(&mut d, |f| {
        f.refuse = true;
        f.out("DP-1").connected = true;
        f.arrange("DP-1", 0, (1920, 0));
    });
    let status = d.ctrl.status(d.ctrl.backend().now());
    assert_eq!(status.primary.map(|p| p.name).as_deref(), Some("DP-1"));
    assert!(status.poster_error.is_some());
}

// --- What the user has arranged counts -------------------------------------------------------------------

#[test]
fn a_place_the_user_gives_to_an_output_perdeon_could_not_place_counts() {
    let mut d = Daemon::start(x11(pair()));
    d.externally(|f| unplug(f, "HDMI-1"));
    event(&mut d, |f| {
        f.refuse = true;
        f.out("HDMI-1").connected = true;
    });
    assert!(problem(&d).is_some());
    wait(&mut d, LATER);
    d.server().refuse = false;
    d.externally(|f| f.arrange("HDMI-1", 1, (0, 1080)));
    d.ctrl.on_topology_changed().unwrap();
    let below = Some(Rect::new(0, 1080, 1920, 1080));
    assert_eq!((area(&d, "HDMI-1"), problem(&d)), (below, None));
}

#[test]
fn a_change_made_while_the_configured_primary_is_missing_counts() {
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    event(&mut d, |f| unplug(f, "DP-1"));
    wait(&mut d, LATER);
    event(&mut d, |f| f.arrange("HDMI-1", 1, (1920, 0))); // a smaller resolution
    event(&mut d, |f| unplug(f, "HDMI-1"));
    event(&mut d, |f| {
        f.out("DP-1").connected = true;
        f.arrange("DP-1", 0, (0, 0));
    });
    event(&mut d, |f| f.out("HDMI-1").connected = true);
    let smaller = Rect::new(1920, 0, 1920, 1080);
    assert_eq!(area(&d, "HDMI-1"), Some(smaller));
}

#[test]
fn a_change_by_the_user_is_saved_even_if_the_reaction_to_it_fails() {
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    event(&mut d, |f| {
        f.arrange("HDMI-1", 1, (0, 0));
        unplug(f, "DP-1"); // without it there is nothing to do but to say so
    });
    assert!(problem(&d).is_some());
    let saved = d.saved().snapshot.unwrap();
    assert_eq!(saved.find("HDMI-1").map(|o| o.rect()), Some(MAIN));
}

#[test]
fn a_placement_that_is_shown_late_does_not_count_as_the_users() {
    let mut fake = x11(pair());
    fake.switch_off("HDMI-1");
    let mut d = Daemon::prepare(fake, "");
    d.server().lag_next = Some(Duration::from_millis(2500));
    let now = d.ctrl.backend().now();
    let _ = d.ctrl.startup(&mut idle(), now);
    assert_eq!(area(&d, "HDMI-1"), None);
    wait(&mut d, Duration::from_secs(2));
    event(&mut d, |f| f.catch_up());
    assert_eq!(covered(&d), ["HDMI-1"]);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), None);
}

// --- Status and answers ----------------------------------------------------------------------------------

#[test]
fn a_poster_request_with_the_main_monitor_off_says_so() {
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    event(&mut d, |f| f.switch_off("DP-1"));
    // The TV is the only screen with a picture, so it is not covered.
    d.ctrl.set_mode(POSTER).unwrap();
    assert!(covered(&d).is_empty());
    let err = d.ctrl.poster_request_result().unwrap_err();
    assert!(err.contains("DP-1") && err.contains("off"), "{err}");
}

#[test]
fn status_says_that_the_configured_primary_is_missing_after_a_mirror() {
    let mut fake = x11(pair_and_free_connector());
    fake.out("DP-3").connected = true;
    fake.arrange("DP-3", 0, (5760, 0));
    let mut d = Daemon::start_with(fake, PRIMARY_NAMED);
    d.ctrl.set_mode(MIRROR).unwrap();
    event(&mut d, |f| unplug(f, "DP-1"));
    let _ = d.ctrl.set_mode(POSTER);
    assert!(!topology(&d).has_overlapping_outputs());
    assert!(covered(&d).is_empty());
    assert!(problem(&d).is_some_and(|p| p.contains("DP-1")));
}

#[test]
fn a_reload_counts_even_if_the_screens_cannot_follow() {
    for mirrored in [false, true] {
        let mut fake = x11(pair_and_free_connector());
        fake.out("DP-3").connected = true;
        fake.arrange("DP-3", 0, (5760, 0));
        let mut d = Daemon::start_with(fake, TV_NAMED);
        if mirrored {
            d.ctrl.set_mode(MIRROR).unwrap();
            assert_ne!(area(&d, "DP-3"), Some(MAIN), "it is not for the poster");
        }
        // The new config wants a poster on every output, or all of them in the mirror.
        d.server().fail_queries = 1;
        let problem_now = d
            .ctrl
            .reload_config(config("[mirror]\nrestore_mode = \"max\"\n"));
        assert!(problem_now.is_some());
        assert_eq!(problem(&d), problem_now);
        assert!(d.state.exists());

        wait(&mut d, LATER);
        housekeeping(&mut d);
        assert_eq!(problem(&d), None);
        if mirrored {
            assert_eq!(area(&d, "DP-3").map(|r| (r.x, r.y)), Some((0, 0)));
        } else {
            assert_eq!(covered(&d), ["HDMI-1", "DP-3"]);
        }
    }
}

#[test]
fn an_event_whose_look_fails_is_followed_later() {
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    event(&mut d, |f| unplug(f, "DP-1"));
    for _ in 0..10 {
        wait(&mut d, 2 * LATER);
        housekeeping(&mut d); // until it gives up
    }
    event(&mut d, |f| {
        f.fail_queries = 2;
        f.out("DP-1").connected = true;
        f.arrange("DP-1", 0, (0, 0));
    });
    assert!(problem(&d).is_some());
    wait(&mut d, LATER);
    housekeeping(&mut d);
    assert_eq!((covered(&d), problem(&d)), (vec!["HDMI-1"], None));
}

// --- Crashes ---------------------------------------------------------------------------------------------

#[test]
fn a_mirror_from_before_the_start_is_back_after_a_crash_and_quit() {
    let mut fake = x11(pair());
    fake.arrange("HDMI-1", 0, (0, 0));
    let before = fake.layout();
    let mut d = Daemon::prepare(fake, "");
    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(area(&d, "HDMI-1"), Some(MAIN));
    let mut d = restart(d, "");
    assert_eq!(covered(&d), ["HDMI-1"]);
    assert!(d.ctrl.shutdown());
    assert_eq!(d.server().layout(), before);
}

#[test]
fn a_crash_while_the_configured_primary_is_missing_keeps_the_original_layout() {
    let mut fake = x11(pair_and_free_connector());
    fake.out("DP-3").connected = true;
    let mut d = Daemon::start_with(fake, PRIMARY_NAMED);
    assert_eq!(covered(&d), ["HDMI-1", "DP-3"]);
    event(&mut d, |f| {
        unplug(f, "DP-1");
        // The desktop closes the gap.
        f.arrange("HDMI-1", 0, (0, 0));
        f.arrange("DP-3", 0, (3840, 0));
    });
    let mut d = restart(d, PRIMARY_NAMED);
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "DP-3"), None, "it was off before Perdeon");
}

#[test]
fn a_monitor_switched_off_during_a_mirror_is_off_again_after_a_crash_and_quit() {
    let mut d = Daemon::start(x11(pair()));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.switch_off("HDMI-1"));
    d.ctrl.set_mode(AUTO).unwrap();
    assert_eq!(area(&d, "HDMI-1"), None);
    let mut d = restart(d, "");
    assert!(d.ctrl.shutdown());
    assert_eq!(area(&d, "HDMI-1"), None);
}

#[test]
fn a_crash_in_a_mirror_of_nothing_switches_nothing_on() {
    // The lid is closed, and there is nothing to mirror. That is no mirror to recover from.
    let mut d = Daemon::start_with(x11(pair()), PRIMARY_NAMED);
    d.externally(|f| f.switch_off("DP-1"));
    d.ctrl.set_mode(MIRROR).unwrap();
    let d = restart(d, PRIMARY_NAMED);
    assert_eq!(area(&d, "DP-1"), None);
}
