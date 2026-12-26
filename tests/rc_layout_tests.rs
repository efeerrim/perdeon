//! What the mode controller knows, what was requested and what failed: hotplugs, refused changes,
//! late results and rearrangements by the user, in the combinations that used to lose a layout.

mod layout_harness;

use std::fs;
use std::time::{Duration, Instant};

use layout_harness::*;
use perdeon::core::control::{ApiError, ErrorCode};
use perdeon::core::types::{ControlMode, EffectiveMode, Rect, RequestedMode};

const POSTER: RequestedMode = RequestedMode::Poster;
const MIRROR: RequestedMode = RequestedMode::Mirror;
const TV_RIGHT: Rect = Rect::new(1920, 0, 3840, 2160);

fn meeting() -> Processes {
    Processes(vec!["meeting".into()])
}

/// Laptop panel, the external monitor of [`Fake::pair`], and a third one that is not plugged in.
fn pair_and_unplugged_third() -> Fake {
    let mut fake = Fake::pair();
    let mut third = output(3, "DP-3", &[(HD, 60.0)], None);
    third.connected = false;
    fake.topology.outputs.push(third);
    fake
}

fn plug_in_extended(f: &mut Fake) {
    f.out("HDMI-1").connected = true;
    f.arrange("HDMI-1", 0, (1920, 0));
}

fn mode(d: &Daemon) -> (EffectiveMode, ControlMode) {
    (d.ctrl.effective_mode(), d.ctrl.control_mode())
}

fn make_state_dir_unusable(d: &Daemon) {
    // A file where the state directory should be fails for every user, root included.
    let dir = d.state.parent().unwrap();
    fs::remove_dir_all(dir).unwrap();
    fs::write(dir, "").unwrap();
}

// --- The main monitor is never covered on a guess -------------------------------------------------

/// A desktop PC under a window manager that never sets a RandR primary.
fn desktop_without_primary() -> Fake {
    let mut fake = Fake::new(vec![
        output(1, "DP-1", &[(FHD, 60.0)], Some((0, 0))),
        output(2, "HDMI-1", &[(FHD, 60.0)], Some((1920, 0))),
        output(3, "DP-2", &[(HD, 60.0)], None),
    ]);
    fake.out("DP-1").is_primary = false;
    fake.out("DP-2").connected = false;
    fake
}

#[test]
fn without_a_marked_primary_the_main_monitor_stays_the_main_monitor() {
    let mut d = Daemon::start(desktop_without_primary());
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    d.externally(|f| {
        f.arrange("HDMI-1", 0, (0, 0));
        f.arrange("DP-1", 0, (1920, 0));
    });
    let main = Some(Rect::new(1920, 0, 1920, 1080));
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert_eq!(
        d.server().jail,
        main,
        "the pointer stays on the main monitor"
    );

    // Not after a mirror either, and not in the next process after a crash.
    let before = d.server().layout();
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!((d.server().layout(), d.server().jail), (before, main));
    let mut d = d.crash_and_restart("");
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert_eq!(d.server().jail, main);
}

#[test]
fn an_output_that_stood_in_for_the_main_monitor_hands_the_role_back() {
    let mut d = Daemon::start(desktop_without_primary());
    d.externally(|f| f.switch_off("DP-1"));
    assert!(d.server().curtains.is_empty());
    // Perdeon has to change the layout meanwhile. That must not mark the stand-in as primary.
    d.externally(|f| f.out("DP-2").connected = true);
    assert_eq!(d.server().covered(), ["DP-2"]);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.set_mode(POSTER).unwrap();
    assert!(d.server().topology.outputs.iter().all(|o| !o.is_primary));
    // Moving the remaining outputs around does not change the roles.
    d.externally(|f| {
        f.arrange("DP-2", 0, (0, 0));
        f.arrange("HDMI-1", 0, (1280, 0));
    });
    assert_eq!(d.server().covered(), ["DP-2"]);

    d.externally(|f| f.arrange("DP-1", 0, (3200, 0)));
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-2"]);
}

#[test]
fn a_closed_laptop_panel_keeps_the_primary_flag() {
    // RandR leaves the flag on an output that is switched off.
    let mut d = Daemon::start(pair_and_unplugged_third());
    d.externally(|f| f.switch_off("eDP-1"));
    d.externally(|f| f.out("DP-3").connected = true);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(d.server().covered(), ["DP-3"]);
    assert!(d.server().out("eDP-1").is_primary && d.server().area("eDP-1").is_none());

    d.externally(|f| f.arrange("eDP-1", 0, (8000, 0)));
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

// --- The configured primary is missing at the start -----------------------------------------------

#[test]
fn a_mirror_the_user_sets_up_while_the_configured_primary_is_missing_is_left_alone() {
    let mut fake = Fake::pair();
    let mut dock = output(3, "DP-1", &[(FHD, 60.0)], None);
    dock.connected = false;
    fake.topology.outputs.push(dock);
    fake.unplug("HDMI-1");
    let docked = "[general]\nprimary = \"DP-1\"\nposter_outputs = [\"eDP-1\"]\n";
    let mut d = Daemon::prepare(fake, docked);
    let t0 = Instant::now();
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), t0).is_err());

    d.server().out("HDMI-1").connected = true;
    d.server().arrange("HDMI-1", 2, (0, 0));
    for round in 1..5 {
        assert!(
            d.ctrl.on_topology_changed().is_err(),
            "says what is missing"
        );
        let _ = d
            .ctrl
            .retry_startup_if_needed(&mut idle(), t0 + Duration::from_secs(10 * round));
    }
    assert_eq!(d.server().attempts, 0);
    assert_eq!(d.server().area("HDMI-1"), Some(Rect::new(0, 0, 1920, 1080)));
    let status = d.ctrl.status(Instant::now());
    assert!(status.poster_error.unwrap().contains("DP-1"));

    // The dock is what the start was waiting for. The mirror is still the user's.
    d.externally(|f| {
        f.out("DP-1").connected = true;
        f.arrange("DP-1", 0, (1920, 0));
    });
    assert_eq!(d.server().attempts, 0);
}

#[test]
fn a_start_that_is_repeated_does_not_cancel_a_mirror_requested_meanwhile() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (0, 0));
    fake.fail_next = 1;
    let mut d = Daemon::prepare(fake, "");
    let t0 = Instant::now();
    assert!(d.ctrl.startup(&mut idle(), t0).is_err());
    d.ctrl.set_mode(MIRROR).unwrap();
    for s in [2, 60] {
        let now = t0 + Duration::from_secs(s);
        d.ctrl.retry_startup_if_needed(&mut idle(), now).unwrap();
        d.ctrl.poll_triggers(&mut idle(), now).unwrap();
    }
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert!(d.server().topology.has_overlapping_outputs());
}

#[test]
fn a_start_that_failed_for_a_moment_still_splits_the_mirror_from_the_login() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (0, 0));
    fake.fail_next = 1;
    let mut d = Daemon::prepare(fake, "");
    let t0 = Instant::now();
    assert!(d.ctrl.startup(&mut idle(), t0).is_err());
    d.ctrl.on_topology_changed().unwrap();
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), t0).unwrap());
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    d.ctrl.shutdown();
    assert!(d.server().topology.has_overlapping_outputs(), "put back");
}

// --- Quit after a hotplug ---------------------------------------------------------------------------

#[test]
fn quit_keeps_a_monitor_on_that_was_unplugged_and_came_back() {
    let fake = Fake::pair();
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    d.externally(|f| f.unplug("HDMI-1"));
    d.externally(|f| f.out("HDMI-1").connected = true);
    assert_eq!(d.server().layout(), before);
    assert!(d.saved().original.is_none(), "nothing to undo");
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);

    // With a mirror in between, which has to be undone on quit.
    let mut d = Daemon::start(std::mem::replace(d.server(), Fake::pair()));
    d.externally(|f| f.unplug("HDMI-1"));
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.out("HDMI-1").connected = true);
    assert!(d.server().topology.has_overlapping_outputs());
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
}

#[test]
fn quit_does_not_move_a_monitor_to_the_side_the_desktop_had_put_it_on() {
    let mut fake = Fake::pair();
    fake.arrange("eDP-1", 0, (3840, 0));
    fake.arrange("HDMI-1", 0, (0, 0));
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    d.externally(|f| {
        f.unplug("HDMI-1");
        f.arrange("eDP-1", 0, (0, 0));
    });
    d.externally(plug_in_extended);
    assert_eq!(d.server().layout(), before);
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
}

#[test]
fn quit_still_switches_off_a_monitor_that_was_never_on_before() {
    let mut d = Daemon::start(pair_and_unplugged_third());
    let before = d.server().layout();
    // Both at once: one has a recorded place, the other one only a poster because of Perdeon.
    d.externally(|f| f.unplug("HDMI-1"));
    d.externally(|f| {
        f.out("HDMI-1").connected = true;
        f.out("DP-3").connected = true;
    });
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
    assert_eq!(d.server().area("DP-3"), None);
}

// --- Outputs that join a running mirror -------------------------------------------------------------

#[test]
fn a_crash_after_an_output_joined_the_mirror_brings_the_original_back() {
    let mut fake = Fake::pair();
    fake.unplug("HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(plug_in_extended);
    assert!(d.server().topology.has_overlapping_outputs());
    assert!(d.saved().snapshot.is_some());

    let mut d = d.crash_and_restart("");
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    d.ctrl.shutdown();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_state_file_with_only_the_original_layout_is_enough_to_recover() {
    // What earlier builds left behind in that situation.
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (0, 0));
    let mut d = Daemon::prepare(fake, "");
    fs::create_dir_all(d.state.parent().unwrap()).unwrap();
    fs::write(
        &d.state,
        r#"{"version":1,"effective_mode":"mirror","control_mode":"manual_mirror","snapshot":null,
            "original":{"layout":{"outputs":[
            {"name":"eDP-1","is_primary":true,"x":0,"y":0,"width":1920,"height":1080,
             "refresh_hz":60.0,"mode_id":101,"rotation":1,"mode_width":1920,"mode_height":1080},
            {"name":"HDMI-1","is_primary":false,"x":1920,"y":0,"width":3840,"height":2160,
             "refresh_hz":60.0,"mode_id":201,"rotation":1,"mode_width":3840,"mode_height":2160}]},
            "switched_off":[],"mirrored":false},"updated_at_epoch_s":1}"#,
    )
    .unwrap();
    assert!(d.saved().original.is_some());
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
    d.ctrl.shutdown();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn an_output_that_joins_is_not_mirrored_without_recovery_data() {
    let mut fake = Fake::pair();
    fake.unplug("HDMI-1");
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    make_state_dir_unusable(&d);
    plug_in_extended(d.server());
    let err = d.ctrl.on_topology_changed().unwrap_err();
    assert!(err.to_string().contains("recovery data"), "{err}");
    assert_eq!(d.server().attempts, 0);
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));

    // As soon as there is a place to save it to, the mirror is completed.
    fs::remove_file(d.state.parent().unwrap()).unwrap();
    let later = Instant::now() + Duration::from_secs(10);
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), later).unwrap());
    assert!(d.server().topology.has_overlapping_outputs());
}

#[test]
fn an_output_plugged_in_during_a_mode_change_is_not_overlooked() {
    let mut d = Daemon::start(pair_and_unplugged_third());
    d.server().connect_during_change = Some("DP-3");
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(d.server().area("DP-3").map(|r| (r.x, r.y)), Some((0, 0)));

    let mut d = Daemon::start(pair_and_unplugged_third());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().connect_during_change = Some("DP-3");
    d.ctrl.set_mode(POSTER).unwrap();
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

// --- Failed reactions -------------------------------------------------------------------------------

#[test]
fn a_failed_reaction_is_repeated_until_it_succeeds() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.unplug("HDMI-1"));
    plug_in_extended(d.server());
    d.server().fail_next = 2;
    let t0 = Instant::now();
    assert!(d.ctrl.on_topology_changed().is_err());
    let mut retry = |s| {
        let now = t0 + Duration::from_secs(s);
        d.ctrl.retry_startup_if_needed(&mut idle(), now)
    };
    assert!(!retry(0).unwrap(), "not at once");
    assert!(retry(10).is_err());
    assert!(retry(30).unwrap());
    assert!(!retry(60).unwrap(), "done");
    assert!(d.server().topology.has_overlapping_outputs());
    assert_eq!(mode(&d).0, EffectiveMode::Mirror);
}

#[test]
fn an_explicit_mirror_request_checks_the_layout_and_not_the_stored_mode() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.unplug("HDMI-1"));
    plug_in_extended(d.server());
    d.server().refuse = true;
    assert!(d.ctrl.on_topology_changed().is_err());
    assert!(d.ctrl.set_mode(MIRROR).is_err(), "nothing is mirrored");
    d.server().refuse = false;
    d.ctrl.set_mode(MIRROR).unwrap();
    assert!(d.server().topology.has_overlapping_outputs());

    // Also when nobody has reported the change yet.
    d.server().arrange("HDMI-1", 0, (1920, 0));
    d.ctrl.set_mode(MIRROR).unwrap();
    assert!(d.server().topology.has_overlapping_outputs());
    let attempts = d.server().attempts;
    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(d.server().attempts, attempts, "nothing left to do");
}

#[test]
fn outputs_that_return_one_by_one_get_their_place_back() {
    for config in [EXPLICIT, ""] {
        let fake = Fake::pair();
        let before = fake.layout();
        let mut d = Daemon::start_with(fake, config);
        d.server().unplug("eDP-1");
        d.server().unplug("HDMI-1");
        assert!(d.ctrl.on_topology_changed().is_err());
        // The first one is off, and it is not the primary.
        d.server().out("HDMI-1").connected = true;
        let _ = d.ctrl.on_topology_changed();
        assert_eq!((d.server().attempts, d.server().covered().len()), (0, 0));
        d.externally(|f| {
            f.out("eDP-1").connected = true;
            f.arrange("eDP-1", 0, (0, 0));
        });
        assert_eq!(d.server().layout(), before, "{config}");
        assert_eq!(d.server().covered(), ["HDMI-1"]);
        d.ctrl.shutdown();
        assert_eq!(d.server().layout(), before, "{config}");
    }
}

#[test]
fn an_output_that_cannot_be_placed_is_reported_and_placed_later() {
    let mut d = Daemon::start(pair_and_unplugged_third());
    d.server().refuse_output = Some("DP-3");
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(d.server().covered(), ["HDMI-1"], "the others stay covered");
    let status = d.ctrl.status(Instant::now());
    assert!(status.poster_error.unwrap().contains("refused"));

    d.server().refuse_output = None;
    let later = Instant::now() + Duration::from_secs(10);
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), later).unwrap());
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
    assert_eq!(d.ctrl.status(Instant::now()).poster_error, None);
}

// --- Refused changes are not repeated because of their own events -----------------------------------

#[test]
fn events_of_a_failed_start_do_not_shorten_its_backoff() {
    let mut fake = pair_and_unplugged_third();
    fake.arrange("HDMI-1", 2, (0, 0));
    fake.refuse = true;
    let mut d = Daemon::prepare(fake, "");
    let t0 = Instant::now();
    for tick in 0..60 {
        let now = t0 + Duration::from_secs(2 * tick);
        let _ = d.ctrl.retry_startup_if_needed(&mut idle(), now);
        d.ctrl.on_topology_changed().unwrap();
    }
    let attempts = d.server().attempts;
    assert!((4..=8).contains(&attempts), "{attempts} in two minutes");

    // Another layout is a new chance, without waiting.
    d.server().refuse = false;
    d.externally(|f| f.out("DP-3").connected = true);
    let now = t0 + Duration::from_secs(120);
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), now).unwrap());
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

#[test]
fn a_refused_restore_mode_is_not_repeated_on_every_event() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (1920, 0));
    fake.refuse = true;
    let max = "[mirror]\nrestore_mode = \"max\"\n";
    let mut d = Daemon::start_with(fake, max);
    let t0 = Instant::now();
    for _ in 0..20 {
        d.ctrl.on_topology_changed().unwrap();
    }
    assert_eq!(d.server().attempts, 1, "all of these were its own events");
    assert_eq!(d.server().covered(), ["HDMI-1"]);

    // The timer tries again, but not forever.
    for tick in 0..600 {
        let now = t0 + Duration::from_secs(2 * tick);
        d.ctrl.retry_startup_if_needed(&mut idle(), now).unwrap();
        d.ctrl.on_topology_changed().unwrap();
    }
    let attempts = d.server().attempts;
    assert!((4..=7).contains(&attempts), "{attempts} in 20 minutes");

    // What the user does then is a new chance.
    d.server().refuse = false;
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 100)));
    assert_eq!(d.server().refresh("HDMI-1"), 30.0);
    assert_eq!(d.server().area("HDMI-1").map(|r| r.y), Some(100));
}

#[test]
fn a_server_that_takes_an_accepted_change_back_is_not_asked_in_a_loop() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (1920, 0));
    let mut d = Daemon::start_with(fake, "[mirror]\nrestore_mode = \"3840x2160@30\"\n");
    assert_eq!(d.server().refresh("HDMI-1"), 30.0);
    d.server().refuse = true;
    // The desktop insists on its own mode. That is one more try, and then none per event.
    for _ in 0..10 {
        d.externally(|f| f.arrange("HDMI-1", 2, (1920, 0)));
    }
    assert_eq!(d.server().attempts, 2);
}

/// Lets the automation try for ten more minutes and returns how often it asked for another layout.
fn attempts_while_the_meeting_lasts(d: &mut Daemon, now: &mut Instant) -> usize {
    let before = d.server().attempts;
    for _ in 0..300 {
        *now += Duration::from_secs(2);
        let _ = d.ctrl.poll_triggers(&mut meeting(), *now);
        let _ = d.ctrl.retry_startup_if_needed(&mut meeting(), *now);
        let _ = d.ctrl.on_topology_changed();
    }
    d.server().attempts - before
}

#[test]
fn an_automatic_mirror_that_disturbed_the_screens_is_not_repeated() {
    let failures: [fn(&mut Fake); 2] = [|f| f.refuse_visibly = true, |f| f.lie_about_mirror = true];
    for fail in failures {
        let mut d = Daemon::start(pair_and_unplugged_third());
        let mut now = Instant::now();
        fail(d.server());
        assert_eq!(attempts_while_the_meeting_lasts(&mut d, &mut now), 1);
        assert_eq!(d.server().covered(), ["HDMI-1"]);

        // Every request gets one attempt of its own.
        for request in [MIRROR, RequestedMode::Auto] {
            let before = d.server().attempts;
            assert!(d.ctrl.set_mode(request).is_err());
            assert_eq!(d.server().attempts, before + 1);
            assert_eq!(attempts_while_the_meeting_lasts(&mut d, &mut now), 0);
        }

        // Other displays are another chance.
        (d.server().refuse_visibly, d.server().lie_about_mirror) = (false, false);
        d.externally(|f| f.out("DP-3").connected = true);
        attempts_while_the_meeting_lasts(&mut d, &mut now);
        assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));
    }
}

#[test]
fn an_automatic_mirror_that_was_refused_before_any_change_is_repeated() {
    let mut d = Daemon::start(Fake::pair());
    let mut now = Instant::now();
    d.server().refuse = true;
    assert!(attempts_while_the_meeting_lasts(&mut d, &mut now) > 5);
    d.server().refuse = false;
    attempts_while_the_meeting_lasts(&mut d, &mut now);
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));
}

#[test]
fn a_client_gets_the_original_error_of_a_mirror_that_disturbed_the_screens() {
    let mut d = Daemon::start(Fake::pair());
    d.server().refuse_visibly = true;
    let err = d.ctrl.set_mode(MIRROR).unwrap_err();
    let original = err.downcast_ref::<ApiError>().expect("the typed error");
    assert_eq!(original.code, ErrorCode::DisplayBackendError);
    assert_eq!(err.to_string(), original.to_string());
}

#[test]
fn the_posters_follow_a_change_that_a_failed_mirror_saw_first() {
    let mut d = Daemon::start(Fake::pair());
    d.server().refuse_visibly = true;
    let now = Instant::now();
    assert!(d.ctrl.poll_triggers(&mut meeting(), now).is_err());
    d.server().arrange("HDMI-1", 0, (1920, 300));
    let later = now + Duration::from_secs(60);
    assert!(d.ctrl.poll_triggers(&mut meeting(), later).is_err());
    // Windows and macOS only look at the layout again if it differs from what was seen last.
    assert!(!d.ctrl.notice_layout_change().unwrap());
    d.ctrl
        .retry_startup_if_needed(&mut meeting(), later)
        .unwrap();
    let area = d.server().area("HDMI-1").unwrap();
    assert_eq!(d.server().curtains, [("HDMI-1".to_string(), area)]);
    assert_eq!((area.x, area.y), (1920, 300));
    assert!(d.ctrl.shutdown());
    assert_eq!(d.server().area("HDMI-1"), Some(area));
}

#[test]
fn a_quit_tells_whether_the_layout_is_back() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().refuse = true;
    assert!(!d.ctrl.shutdown());
}

// --- Sleep and screen lock --------------------------------------------------------------------------

#[test]
fn unlocking_the_screen_does_not_end_a_mirror() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    let attempts = d.server().attempts;
    d.ctrl.on_wake_resume(true).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.server().attempts, attempts);
}

#[test]
fn a_locked_screen_keeps_the_mode_and_pauses_automation() {
    let mut d = Daemon::start(Fake::pair());
    let t0 = Instant::now();
    d.ctrl.on_screen_locked();
    d.ctrl.poll_triggers(&mut meeting(), t0).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    // Waking up shows the lock screen first.
    d.ctrl.on_wake_resume(true).unwrap();
    d.ctrl.poll_triggers(&mut meeting(), t0).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    d.ctrl.on_screen_unlocked().unwrap();
    d.ctrl
        .poll_triggers(&mut meeting(), t0 + Duration::from_secs(1))
        .unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));

    d.ctrl.set_mode(MIRROR).unwrap();
    let attempts = d.server().attempts;
    d.ctrl.on_screen_locked();
    d.ctrl.on_screen_unlocked().unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.server().attempts, attempts);
}

#[test]
fn a_resume_with_a_live_trigger_changes_the_layout_once() {
    let mut d = Daemon::start(Fake::pair());
    let t0 = Instant::now();
    d.ctrl.poll_triggers(&mut meeting(), t0).unwrap();
    d.ctrl.on_prepare_for_sleep().unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    let changes = d.server().changes;
    for (i, rearm) in [true, true, false].into_iter().enumerate() {
        d.ctrl.on_wake_resume(rearm).unwrap();
        let now = t0 + Duration::from_secs(1 + i as u64);
        d.ctrl.poll_triggers(&mut meeting(), now).unwrap();
        assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));
    }
    assert_eq!(d.server().changes, changes + 1);
}

#[test]
fn a_sleep_that_could_not_show_the_poster_is_made_up_for_after_the_resume() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().refuse = true;
    assert!(d.ctrl.on_prepare_for_sleep().is_err());
    d.server().refuse = false;
    let now = Instant::now() + Duration::from_secs(5);
    d.ctrl.poll_triggers(&mut idle(), now).unwrap();
    assert_eq!(mode(&d).0, EffectiveMode::Mirror, "still asleep");
    d.ctrl.on_wake_resume(true).unwrap();
    d.ctrl.poll_triggers(&mut idle(), now).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    assert_eq!(d.server().covered(), ["HDMI-1"]);
}

#[test]
fn a_refresh_that_fails_during_the_resume_is_repeated() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.on_prepare_for_sleep().unwrap();
    d.server().unplug("HDMI-1");
    d.ctrl.on_topology_changed().unwrap();
    d.server().out("HDMI-1").connected = true;
    d.server().fail_queries = 1;
    assert!(d.ctrl.on_wake_resume(true).is_err());
    let later = Instant::now() + Duration::from_secs(5);
    assert!(d.ctrl.retry_startup_if_needed(&mut idle(), later).unwrap());
    assert_eq!(d.server().covered(), ["HDMI-1"]);
}

// --- The mirror ends outside of Perdeon -------------------------------------------------------------

#[test]
fn extending_the_outputs_in_the_display_settings_ends_the_mirror() {
    let mut d = Daemon::start(Fake::pair());
    let now = Instant::now();
    d.ctrl.poll_triggers(&mut meeting(), now).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));
    let changes = d.server().changes;
    let chosen = Rect::new(1920, 300, 1920, 1080);
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 300)));

    // Like `perdeon mode poster` while the meeting is running, but with the user's layout.
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::ManualPoster));
    assert_eq!(d.server().area("HDMI-1"), Some(chosen));
    assert_eq!(d.server().curtains, [("HDMI-1".to_string(), chosen)]);
    assert!(d.server().jail.is_some());
    let later = now + Duration::from_secs(60);
    d.ctrl.poll_triggers(&mut meeting(), later).unwrap();
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(d.server().changes, changes);
    assert_eq!(d.saved().effective_mode, EffectiveMode::Poster);
    d.ctrl.shutdown();
    assert_eq!(d.server().area("HDMI-1"), Some(chosen));
}

#[test]
fn steps_on_the_way_to_a_mirror_are_not_taken_for_an_extension() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    let changes = d.server().changes;
    // The event comes while the display server is reprogramming the outputs once more.
    d.server().arrange("HDMI-1", 0, (1920, 0));
    d.server()
        .later
        .push((3, |f| f.arrange("HDMI-1", 2, (1920, 0))));
    d.server()
        .later
        .push((8, |f| f.arrange("HDMI-1", 2, (0, 0))));
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.server().changes, changes);

    // Switched off and on again on the way.
    d.externally(|f| f.switch_off("HDMI-1"));
    d.externally(|f| f.arrange("HDMI-1", 2, (0, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.server().changes, changes);
}

#[test]
fn entering_the_mirror_waits_for_a_server_that_works_in_steps() {
    let mut d = Daemon::start(Fake::pair());
    d.server().lie_about_mirror = true;
    d.server().later = vec![
        (3, |f| f.switch_off("HDMI-1")),
        (5, |f| f.arrange("HDMI-1", 2, (1920, 0))),
        (7, |f| f.arrange("HDMI-1", 2, (0, 0))),
    ];
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    d.server().later.clear();
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn the_answer_of_the_desktop_to_a_hotplug_does_not_end_the_mirror() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(MIRROR).unwrap();
    d.externally(|f| f.unplug("HDMI-1"));
    d.externally(plug_in_extended);
    assert!(d.server().topology.has_overlapping_outputs());
    // Muffin applies the layout it remembers for these monitors a moment later.
    d.externally(|f| f.arrange("HDMI-1", 0, (1920, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert!(d.server().topology.has_overlapping_outputs());
}

#[test]
fn the_answer_of_the_desktop_to_a_resume_does_not_end_the_mirror() {
    let extended = |f: &mut Fake| f.arrange("HDMI-1", 0, (1920, 0));
    let mut d = Daemon::start_with(Fake::pair(), "[general]\nposter_on_sleep = false\n");
    d.ctrl.set_mode(MIRROR).unwrap();
    d.ctrl.on_prepare_for_sleep().unwrap();
    // The first event can be faster than the daemon's own look at the outputs.
    d.externally(extended);
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    d.ctrl.on_wake_resume(true).unwrap();
    d.externally(extended);
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert!(d.server().topology.has_overlapping_outputs());
}

#[test]
fn a_change_that_leaves_the_mirror_is_accepted_as_it_is() {
    let mut fake = pair_and_unplugged_third();
    fake.out("DP-3").connected = true;
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    let changes = d.server().changes;
    // One of two mirrored outputs is extended: the other one still shows the primary.
    d.externally(|f| f.arrange("DP-3", 0, (1920, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.server().changes, changes);
    // Asking for the mirror completes it again.
    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(d.server().area("DP-3").map(|r| r.x), Some(0));
}

#[test]
fn a_poster_request_whose_result_comes_late_is_accepted() {
    let mut d = Daemon::start(Fake::pair());
    let before = d.server().layout();
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().lie_about_extend = true;
    assert!(d.ctrl.set_mode(POSTER).is_err());
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    let changes = d.server().changes;
    d.externally(|f| f.arrange("HDMI-1", 0, (1920, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::ManualPoster));
    assert_eq!(d.server().changes, changes);
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert_eq!(d.server().layout(), before);
    assert!(d.saved().original.is_none(), "nothing left to undo");
}

#[test]
fn the_late_end_of_an_automatic_mirror_stays_automatic() {
    let mut d = Daemon::start_with(Fake::pair(), "[mirror]\ngrace_ms = 0\n");
    let t0 = Instant::now();
    d.ctrl.poll_triggers(&mut meeting(), t0).unwrap();
    d.server().lie_about_extend = true;
    let ended = t0 + Duration::from_secs(100);
    assert!(d.ctrl.poll_triggers(&mut idle(), ended).is_err());
    d.externally(|f| f.arrange("HDMI-1", 0, (1920, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    d.server().lie_about_extend = false;
    let next = t0 + Duration::from_secs(200);
    d.ctrl.poll_triggers(&mut meeting(), next).unwrap();
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::Auto));
}

#[test]
fn a_mirror_that_comes_late_is_still_undone_on_quit() {
    let mut fake = Fake::pair();
    fake.lie_about_mirror = true;
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    assert!(d.ctrl.set_mode(MIRROR).is_err());
    assert_eq!(mode(&d), (EffectiveMode::Poster, ControlMode::Auto));
    // In two steps, which must not end up in the recorded layout.
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 0)));
    d.externally(|f| f.arrange("HDMI-1", 2, (0, 0)));
    assert_eq!(mode(&d), (EffectiveMode::Mirror, ControlMode::ManualMirror));
    assert_eq!(d.saved().snapshot, Some(before.clone()));
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
}

// --- Mirrors of the user survive a hotplug ----------------------------------------------------------

#[test]
fn plugging_in_an_output_does_not_split_the_users_mirror_of_another() {
    let mut d = Daemon::start(pair_and_unplugged_third());
    d.externally(|f| f.arrange("HDMI-1", 2, (0, 0)));
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(d.server().area("HDMI-1"), Some(Rect::new(0, 0, 1920, 1080)));
    assert_eq!(d.server().area("DP-3"), Some(Rect::new(1920, 0, 1280, 720)));
    assert_eq!(d.server().covered(), ["DP-3"]);

    // Asking for poster mode is what splits it, at the place it had.
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(d.server().area("HDMI-1"), Some(TV_RIGHT));
}

#[test]
fn a_mirrored_projector_that_is_no_poster_output_is_left_alone() {
    // The backend does not list the TV that is not connected, like GNOME on Wayland.
    let other_tv = "[general]\nprimary = \"eDP-1\"\nposter_outputs = [\"DP-9\"]\n";
    let projector = || output(2, "PROJ", &[(FHD, 60.0)], Some((0, 0)));
    let panel = || output(1, "eDP-1", &[(FHD, 60.0)], Some((0, 0)));

    let mut d = Daemon::start_with(Fake::new(vec![panel()]), other_tv);
    d.externally(|f| f.topology.outputs.push(projector()));
    assert_eq!(d.server().attempts, 0);
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(d.server().area("PROJ"), Some(Rect::new(0, 0, 1920, 1080)));

    // Nor is it split when it was there before Perdeon.
    let mut d = Daemon::start_with(Fake::new(vec![panel(), projector()]), other_tv);
    assert_eq!(d.server().attempts, 0);
}

// --- restore_mode decides about the mode only -------------------------------------------------------

#[test]
fn explicit_restore_modes_leave_the_positions_to_the_user() {
    for restore_mode in ["max", "3840x2160@30"] {
        let config = format!("[mirror]\nrestore_mode = \"{restore_mode}\"\n");
        let mut fake = Fake::pair();
        fake.arrange("HDMI-1", 1, (0, 0));
        fake.arrange("eDP-1", 0, (3840, 500));
        let before = fake.layout();
        let mut d = Daemon::start_with(fake, &config);
        assert_eq!((d.server().attempts, d.server().layout()), (0, before));

        // Moved by the user, and moved together with a mode that is not the configured one.
        d.externally(|f| f.arrange("eDP-1", 0, (3840, 900)));
        assert_eq!(d.server().attempts, 0);
        d.externally(|f| {
            f.arrange("HDMI-1", 2, (0, 0));
            f.arrange("eDP-1", 0, (1920, 0));
        });
        let tv_left = Rect::new(0, 0, 3840, 2160);
        let panel = Rect::new(3840, 0, 1920, 1080);
        assert_eq!(d.server().area("HDMI-1"), Some(tv_left));
        assert_eq!(d.server().area("eDP-1"), Some(panel));
        assert_eq!(d.server().refresh("HDMI-1"), 30.0);

        d.ctrl.set_mode(MIRROR).unwrap();
        d.ctrl.set_mode(POSTER).unwrap();
        assert_eq!(d.server().area("HDMI-1"), Some(tv_left));
        assert_eq!(d.server().area("eDP-1"), Some(panel));
    }
}

#[test]
fn an_enforced_mode_only_moves_neighbours_as_far_as_the_new_size_requires() {
    // From left to right: TV that has to grow, panel, and a monitor below the panel.
    let fake = Fake::new(vec![
        output(1, "eDP-1", &[(FHD, 60.0)], Some((1920, 0))),
        output(2, "HDMI-1", &[(FHD, 60.0), (UHD, 30.0)], Some((0, 0))),
        output(3, "DP-3", &[(HD, 60.0)], Some((1920, 1080))),
    ]);
    let mut d = Daemon::start_with(fake, "[mirror]\nrestore_mode = \"max\"\n");
    assert_eq!(d.server().area("HDMI-1"), Some(Rect::new(0, 0, 3840, 2160)));
    assert_eq!(
        d.server().area("eDP-1"),
        Some(Rect::new(3840, 0, 1920, 1080))
    );
    assert_eq!(
        d.server().area("DP-3"),
        Some(Rect::new(3840, 1080, 1280, 720))
    );
}

// --- A primary that is switched off stays off -------------------------------------------------------

#[test]
fn a_closed_laptop_panel_is_not_switched_on_again() {
    // Neither to enforce a mode ...
    let max = format!("{EXPLICIT}[mirror]\nrestore_mode = \"max\"\n");
    let mut d = Daemon::start_with(Fake::pair(), &max);
    d.externally(|f| {
        f.switch_off("eDP-1");
        f.arrange("HDMI-1", 0, (0, 0));
    });
    assert_eq!(d.server().area("eDP-1"), None);
    assert!(d.server().curtains.is_empty() && d.server().jail.is_none());
    assert_eq!(d.ctrl.status(Instant::now()).poster_error, None);

    // ... nor to place another monitor ...
    let explicit = "[general]\nprimary = \"eDP-1\"\n";
    let mut d = Daemon::start_with(pair_and_unplugged_third(), explicit);
    d.externally(|f| f.switch_off("eDP-1"));
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(d.server().area("eDP-1"), None);
    assert!(
        d.server().curtains.is_empty(),
        "somebody is looking at them"
    );

    // ... nor to enter or leave a mirror of the others.
    d.ctrl.set_mode(MIRROR).unwrap();
    assert_eq!(d.server().area("eDP-1"), None);
    assert_eq!(
        d.server().area("DP-3").map(|r| r.x),
        d.server().area("HDMI-1").map(|r| r.x)
    );
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(d.server().area("eDP-1"), None);
    assert!(!d.server().topology.has_overlapping_outputs());

    // With the panel back on everything is as usual, including the monitor that had to wait.
    d.externally(|f| f.arrange("eDP-1", 0, (8000, 0)));
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

#[test]
fn a_monitor_that_was_plugged_in_while_the_panel_was_closed_is_placed_afterwards() {
    let explicit = "[general]\nprimary = \"eDP-1\"\n";
    let mut d = Daemon::start_with(pair_and_unplugged_third(), explicit);
    d.externally(|f| f.switch_off("eDP-1"));
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(d.server().area("DP-3"), None);
    d.externally(|f| f.arrange("eDP-1", 0, (0, 0)));
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

// --- CRTCs ------------------------------------------------------------------------------------------

/// Connector order matters: the new output is listed before the running one.
fn running_monitor_behind_a_free_connector() -> Fake {
    let mut free = output(2, "HDMI-1", &[(FHD, 60.0)], None);
    free.connected = false;
    let mut running = output(3, "DP-1", &[(FHD, 60.0)], Some((1920, 0)));
    running.crtc = Some(20);
    Fake::new(vec![
        output(1, "eDP-1", &[(FHD, 60.0)], Some((0, 0))),
        free,
        running,
    ])
}

fn planned_crtc(d: &mut Daemon, name: &str) -> u32 {
    let plan = d.server().last_plan.clone().unwrap();
    plan.outputs.iter().find(|o| o.name == name).unwrap().crtc
}

#[test]
fn a_new_output_does_not_take_the_crtc_of_a_running_one() {
    for config in ["", "[mirror]\nrestore_mode = \"max\"\nmax_refresh = 60\n"] {
        let mut d = Daemon::start_with(running_monitor_behind_a_free_connector(), config);
        d.externally(|f| f.out("HDMI-1").connected = true);
        assert_eq!(planned_crtc(&mut d, "DP-1"), 20);
        assert_eq!(planned_crtc(&mut d, "HDMI-1"), 30);

        // Neither one with a recorded place, while another output has its former CRTC.
        d.externally(|f| f.unplug("HDMI-1"));
        d.externally(|f| f.out("HDMI-1").connected = true);
        assert_eq!(planned_crtc(&mut d, "DP-1"), 20);
    }
}

#[test]
fn a_running_output_makes_room_only_if_there_is_no_other_way() {
    let mut fake = running_monitor_behind_a_free_connector();
    fake.out("HDMI-1").available_crtcs = vec![20];
    let mut d = Daemon::start(fake);
    d.externally(|f| f.out("HDMI-1").connected = true);
    assert_eq!(planned_crtc(&mut d, "HDMI-1"), 20);
    assert_eq!(planned_crtc(&mut d, "DP-1"), 30);
}

#[test]
fn one_monitor_too_many_does_not_keep_the_others_mirrored() {
    let mut fake = running_monitor_behind_a_free_connector();
    for name in ["eDP-1", "HDMI-1", "DP-1"] {
        fake.out(name).available_crtcs = vec![10, 20];
    }
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(MIRROR).unwrap();
    d.server().out("HDMI-1").connected = true;
    d.ctrl.set_mode(POSTER).unwrap();
    assert_eq!(d.server().covered(), ["DP-1"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_rollback_gives_a_taken_crtc_back_to_the_output_it_was_driving() {
    use perdeon::x11::randr::{crtc_rollback, CrtcConfig};

    let before = running_monitor_behind_a_free_connector().topology;
    let running = CrtcConfig {
        crtc: 20,
        x: 1920,
        y: 0,
        mode_id: 301,
        rotation: 1,
        outputs: vec![3],
    };
    let idle = CrtcConfig {
        crtc: 30,
        x: 0,
        y: 0,
        mode_id: 0,
        rotation: 1,
        outputs: Vec::new(),
    };
    // HDMI-1 was put on 20, DP-1 on 30: 30 has to let go of DP-1 before 20 shows it again.
    assert_eq!(crtc_rollback(&before, &[20, 20, 30]), [idle, running]);
}

/// The user names the outputs for the poster. A guess about the main monitor must not overrule that.
#[test]
fn an_output_named_for_the_poster_is_never_taken_for_the_main_one() {
    let named = "[general]\nposter_outputs = [\"eDP-1\"]\n";
    let mut d = Daemon::start_with(Fake::pair(), named);
    assert_eq!(d.server().covered(), ["eDP-1"]);

    // Named only after a crash: the main monitor remembered from before does not count either.
    let mut d = Daemon::start(Fake::pair()).crash_and_restart(named);
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().covered(), ["eDP-1"]);

    // The only screen that is on stays usable.
    let mut alone = Fake::pair();
    alone.unplug("HDMI-1");
    let mut d = Daemon::start_with(alone, named);
    assert!(d.server().covered().is_empty());
}
