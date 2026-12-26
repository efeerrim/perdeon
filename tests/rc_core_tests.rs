//! Layout policy of the mode controller, checked against a display server that can misbehave.

mod layout_harness;

use std::fs;
use std::time::{Duration, Instant};

use layout_harness::*;
use perdeon::core::types::{ControlMode, EffectiveMode, Rect, RequestedMode};
use perdeon::modes::UNSUPPORTED_PREFIX;
use perdeon::state::{load_state, save_state, PersistedState, StateError};
use tempfile::TempDir;

// --- P2: a valid extended layout is left alone -------------------------------------------------

#[test]
fn starting_on_an_extended_layout_changes_nothing_and_quit_leaves_nothing() {
    // Scaled outputs: logical size 1440x900 and 2560x1440, physical 2880x1800 and 3840x2160.
    let mut fake = Fake::new(vec![
        output(1, "eDP-1", &[((2880, 1800), 60.0)], Some((0, 0))),
        output(2, "DP-1", &[(UHD, 60.0), (UHD, 30.0)], Some((1440, 0))),
    ]);
    fake.out("eDP-1").geometry = Some(Rect::new(0, 0, 1440, 900));
    fake.out("DP-1").geometry = Some(Rect::new(1440, 0, 2560, 1440));
    let before = fake.layout();

    let mut d = Daemon::start(fake);
    assert_eq!(d.server().changes, 0);
    assert_eq!(d.server().covered(), ["DP-1"]);
    assert_eq!(d.saved().snapshot, Some(before.clone()));

    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(
        d.server().layout(),
        before,
        "scale and 60 Hz survive a mirror"
    );

    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
    let saved = d.saved();
    assert_eq!((saved.snapshot, saved.original), (None, None));
    assert_eq!(saved.effective_mode, EffectiveMode::Poster);
}

#[test]
fn stale_poster_state_from_an_older_version_does_not_influence_the_start() {
    let d = Daemon::prepare(Fake::pair(), "");
    // Exactly what 0.2.0 leaves behind after a clean quit: poster mode with a snapshot.
    fs::create_dir_all(d.state.parent().unwrap()).unwrap();
    fs::write(
        &d.state,
        r#"{"version":1,"effective_mode":"poster","control_mode":"auto","snapshot":{"outputs":[
            {"name":"eDP-1","is_primary":true,"x":3840,"y":0,"width":1920,"height":1080,
             "refresh_hz":60.0,"mode_id":101,"rotation":1},
            {"name":"HDMI-1","is_primary":false,"x":0,"y":0,"width":3840,"height":2160,
             "refresh_hz":30.0,"mode_id":202,"rotation":1}]},"updated_at_epoch_s":1}"#,
    )
    .unwrap();
    let mut d = d;
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().changes, 0);
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 0, 3840, 2160))
    );
}

#[test]
fn explicit_restore_modes_still_enforce_the_mode_the_user_asked_for() {
    let mut d = Daemon::start_with(Fake::pair(), "[mirror]\nrestore_mode = \"max\"\n");
    assert_eq!(
        d.server().refresh("HDMI-1"),
        30.0,
        "max honours max_refresh"
    );
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 0)));
    assert_eq!(d.server().area("HDMI-1").unwrap().width, 3840);

    let mut d = Daemon::start_with(Fake::pair(), "[mirror]\nrestore_mode = \"1920x1080@60\"\n");
    assert_eq!(d.server().area("HDMI-1").unwrap().width, 1920);
    d.ctrl.shutdown();
    assert_eq!(
        d.server().area("HDMI-1").unwrap().width,
        3840,
        "quit undoes it"
    );
}

// --- P3: user changes are adopted --------------------------------------------------------------

#[test]
fn a_layout_chosen_while_poster_mode_runs_is_adopted() {
    let mut d = Daemon::start(Fake::pair());
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 200)));
    let chosen = Rect::new(1920, 200, 1920, 1080);
    assert_eq!(d.server().area("HDMI-1"), Some(chosen));
    assert_eq!(d.server().curtains, [("HDMI-1".to_string(), chosen)]);
    assert_eq!((d.server().changes, d.server().external_changes), (0, 1));

    // The same event once more, and a mirror in between, still end up there.
    d.ctrl.on_topology_changed().unwrap();
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.on_topology_changed().unwrap();
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(d.server().area("HDMI-1"), Some(chosen));
    assert_eq!(d.server().external_changes, 1);
    d.ctrl.shutdown();
    assert_eq!(d.server().area("HDMI-1"), Some(chosen));
}

#[test]
fn an_output_the_user_switches_off_stays_off_until_he_switches_it_on() {
    let mut d = Daemon::start(Fake::pair());
    d.externally(|f| f.switch_off("HDMI-1"));
    assert!(d.server().curtains.is_empty());
    assert_eq!(
        d.server().jail,
        None,
        "nothing is confined without a poster"
    );

    // Neither another request nor a mirror switches it on again.
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!((d.server().area("HDMI-1"), d.server().changes), (None, 0));

    // `xrandr --auto` puts it on top of the primary. It belongs where it was.
    d.externally(|f| f.arrange("HDMI-1", 0, (0, 0)));
    let place = Rect::new(1920, 0, 3840, 2160);
    assert_eq!(d.server().area("HDMI-1"), Some(place));
    assert_eq!(d.server().curtains, [("HDMI-1".to_string(), place)]);
}

#[test]
fn a_mirror_the_user_sets_up_is_adopted_without_covering_the_main_screen() {
    let mut d = Daemon::start(Fake::pair());
    d.externally(|f| f.arrange("HDMI-1", 2, (0, 0)));
    assert_eq!(d.server().area("HDMI-1"), Some(Rect::new(0, 0, 1920, 1080)));
    assert!(d.server().curtains.is_empty());
    assert_eq!(d.server().jail, None);
    let status = d.ctrl.status(Instant::now());
    assert!(status.poster_error.unwrap().contains("mirrored"));

    // Asking for poster mode is what splits it.
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 0, 3840, 2160))
    );
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert_eq!(d.ctrl.status(Instant::now()).poster_error, None);
}

#[test]
fn an_unplugged_output_gets_its_place_back_even_if_the_primary_moved_meanwhile() {
    let mut fake = Fake::pair();
    fake.arrange("eDP-1", 0, (3840, 0));
    fake.arrange("HDMI-1", 0, (0, 0));
    let before = fake.layout();
    let mut d = Daemon::start(fake);

    d.externally(|f| {
        f.unplug("HDMI-1");
        f.arrange("eDP-1", 0, (0, 0)); // what desktops do with the remaining screen
    });
    assert!(d.server().curtains.is_empty());
    d.externally(|f| f.out("HDMI-1").connected = true);
    assert_eq!(d.server().layout(), before);
    assert_eq!(d.server().covered(), ["HDMI-1"]);

    // The desktop puts it on the other side on its own.
    d.externally(|f| {
        f.unplug("HDMI-1");
        f.arrange("eDP-1", 0, (0, 0));
    });
    d.externally(|f| {
        f.out("HDMI-1").connected = true;
        f.arrange("HDMI-1", 0, (1920, 0));
    });
    assert_eq!(d.server().layout(), before);
}

#[test]
fn a_new_output_is_placed_without_moving_or_slowing_the_others() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 0, (1920, 300));
    let mut third = output(3, "DP-3", &[(HD, 60.0), (FHD, 30.0)], None);
    third.connected = false;
    fake.topology.outputs.push(third);
    let mut d = Daemon::start(fake);

    // Off when it appears: Perdeon has to place it.
    d.externally(|f| f.out("DP-3").connected = true);
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 300, 3840, 2160))
    );
    assert_eq!(d.server().refresh("HDMI-1"), 60.0);
    let placed = d.server().area("DP-3").unwrap();
    assert_eq!((placed.x, placed.y), (5760, 0));
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);

    // Already arranged by the desktop: nothing is recorded about it, so that is kept.
    let mut fake = Fake::pair();
    let mut third = output(3, "DP-3", &[(HD, 60.0)], None);
    third.connected = false;
    fake.topology.outputs.push(third);
    let mut d = Daemon::start(fake);
    d.externally(|f| {
        f.out("DP-3").connected = true;
        f.arrange("DP-3", 0, (5760, 700));
    });
    assert_eq!(d.server().changes, 0);
    assert_eq!(d.server().covered(), ["HDMI-1", "DP-3"]);
}

// --- P1/P5: the original layout comes back on quit ----------------------------------------------

#[test]
fn quit_switches_an_output_off_again_that_was_off_before_the_start() {
    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert!(d.saved().original.is_some(), "kept for a crash");

    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
    assert_eq!(d.server().area("HDMI-1"), None);

    // Also straight out of mirror mode.
    let mut d = Daemon::start(std::mem::replace(d.server(), Fake::pair()));
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
}

#[test]
fn a_mirror_the_user_had_is_split_at_start_and_put_back_on_quit() {
    let mut fake = Fake::pair();
    fake.arrange("HDMI-1", 2, (0, 0));
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert!(!d.server().topology.has_overlapping_outputs());
    d.ctrl.shutdown();
    assert_eq!(d.server().layout(), before);
}

#[test]
fn quit_leaves_a_layout_alone_that_the_user_rearranged_since() {
    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    d.externally(|f| f.arrange("HDMI-1", 2, (1920, 400)));
    d.ctrl.shutdown();
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 400, 1920, 1080))
    );

    // The same without the event having been handled yet.
    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    d.server().arrange("HDMI-1", 2, (1920, 400));
    d.ctrl.shutdown();
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 400, 1920, 1080))
    );
}

#[test]
fn quit_after_the_left_neighbour_was_unplugged_moves_the_primary_to_the_origin() {
    let mut fake = Fake::pair();
    fake.arrange("eDP-1", 0, (3840, 0));
    fake.arrange("HDMI-1", 0, (0, 0));
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.externally(|f| f.unplug("HDMI-1"));
    d.ctrl.shutdown();
    assert_eq!(d.server().area("eDP-1"), Some(Rect::new(0, 0, 1920, 1080)));
    assert_eq!(d.server().topology.screen_width, 1920);
}

#[test]
fn state_after_a_crash_in_poster_mode_still_restores_the_original_on_quit() {
    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake).crash_and_restart("");
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    d.ctrl.shutdown();
    assert_eq!(d.server().area("HDMI-1"), None);

    // Unless the layout is a different one by then.
    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake).crash_and_restart("");
    d.server().arrange("HDMI-1", 2, (1920, 0));
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    d.ctrl.shutdown();
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 0, 1920, 1080))
    );
}

// --- P4: recovery data survives the mirror ------------------------------------------------------

#[test]
fn outputs_without_a_common_mode_keep_their_recovery_snapshot_while_mirrored() {
    let mut fake = Fake::new(vec![
        output(1, "eDP-1", &[((1920, 1200), 60.0)], Some((2560, 0))),
        output(
            2,
            "DP-1",
            &[((2560, 1440), 60.0), (FHD, 60.0)],
            Some((0, 0)),
        ),
    ]);
    fake.fit_screen();
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(d.server().area("DP-1"), Some(Rect::new(0, 0, 1920, 1080)));
    let mirrored = d.server().changes;
    // Perdeon's own event, and one caused by the user in between.
    d.ctrl.on_topology_changed().unwrap();
    assert_eq!(d.server().changes, mirrored);
    d.externally(|f| f.switch_off("DP-1"));
    d.externally(|f| f.arrange("DP-1", 1, (0, 0)));
    assert_eq!(d.saved().snapshot, Some(before.clone()));
    assert_eq!(d.saved().effective_mode, EffectiveMode::Mirror);

    let mut d = d.crash_and_restart("");
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().layout(), before);
    assert_eq!(d.server().covered(), ["DP-1"]);
}

#[test]
fn a_crash_in_mirror_is_recovered_when_cloned_outputs_have_other_names() {
    let one = vec![("HDMI-1", "LG TV")];
    let both = vec![("HDMI-1", "LG TV"), ("eDP-1", "Built-in")];
    for (config, renamed) in [("", &one), (EXPLICIT, &one), ("", &both), (EXPLICIT, &both)] {
        let mut fake = Fake::pair();
        fake.rename_cloned = renamed.clone();
        let before = fake.layout();
        let mut d = Daemon::start_with(fake, config);
        d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        assert!(d.server().topology.find_output("LG TV").is_some());

        let mut d = d.crash_and_restart(config);
        assert!(d.ctrl.startup(&mut idle(), Instant::now()).unwrap());
        assert_eq!(d.server().layout(), before);
        assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Poster);
        assert_eq!(d.server().covered(), ["HDMI-1"]);
    }
}

#[test]
fn quit_ends_the_mirror_when_cloned_outputs_have_other_names() {
    let one = vec![("HDMI-1", "LG TV")];
    let both = vec![("HDMI-1", "LG TV"), ("eDP-1", "Built-in")];
    for (config, renamed) in [("", &one), (EXPLICIT, &one), ("", &both), (EXPLICIT, &both)] {
        let mut fake = Fake::pair();
        fake.rename_cloned = renamed.clone();
        let before = fake.layout();
        let mut d = Daemon::start_with(fake, config);
        d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        d.ctrl.shutdown();
        assert_eq!(d.server().layout(), before, "{config} {renamed:?}");
        assert_eq!(d.saved().snapshot, None);

        // And back without quitting.
        let mut d = Daemon::start_with(std::mem::replace(d.server(), Fake::pair()), config);
        d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        d.ctrl.set_mode(RequestedMode::Poster).unwrap();
        assert_eq!(d.server().layout(), before, "{config} {renamed:?}");
        assert_eq!(d.server().covered(), ["HDMI-1"]);
    }
}

#[test]
fn a_mirror_crash_the_user_already_repaired_is_not_repaired_again() {
    let mut d = Daemon::start(Fake::pair());
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    let mut d = d.crash_and_restart("");
    d.server().arrange("HDMI-1", 2, (1920, 0));
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().changes, 0);
    assert_eq!(
        d.server().area("HDMI-1"),
        Some(Rect::new(1920, 0, 1920, 1080))
    );
}

// --- P6: only verified changes count ------------------------------------------------------------

#[test]
fn a_mirror_that_did_not_happen_is_reported_and_the_poster_stays() {
    let mut fake = Fake::pair();
    fake.lie_about_mirror = true;
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    let err = d.ctrl.set_mode(RequestedMode::Mirror).unwrap_err();
    assert!(err.to_string().contains("HDMI-1"), "{err}");
    assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(d.ctrl.control_mode(), ControlMode::Auto);
    assert_eq!(d.server().layout(), before);
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert!(d.server().jail.is_some());
    assert_eq!(d.saved().effective_mode, EffectiveMode::Poster);
}

#[test]
fn no_curtain_and_no_confinement_while_the_outputs_are_still_mirrored() {
    let mut d = Daemon::start(Fake::pair());
    let before = d.server().layout();
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.server().lie_about_extend = true;
    assert!(d.ctrl.set_mode(RequestedMode::Poster).is_err());
    assert!(d.server().curtains.is_empty());
    assert_eq!(d.server().jail, None);
    assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Mirror);
    assert_eq!(d.saved().snapshot, Some(before.clone()));

    // A quit that cannot free the outputs leaves the data for the next start.
    d.server().refuse = true;
    d.ctrl.shutdown();
    assert_eq!(d.saved().effective_mode, EffectiveMode::Mirror);
    let mut d = d.crash_and_restart("");
    (d.server().lie_about_extend, d.server().refuse) = (false, false);
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().layout(), before);
}

#[test]
fn mirroring_is_refused_when_the_recovery_data_cannot_be_saved() {
    let mut d = Daemon::start(Fake::pair());
    // A file where the state directory should be fails for every user, root included.
    let dir = d.state.parent().unwrap().to_path_buf();
    fs::remove_dir_all(&dir).unwrap();
    fs::write(&dir, "").unwrap();
    let err = d.ctrl.set_mode(RequestedMode::Mirror).unwrap_err();
    assert!(err.to_string().contains("recovery data"), "{err}");
    assert_eq!(d.server().changes, 0);
    assert_eq!(d.server().covered(), ["HDMI-1"]);
    assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Poster);
}

#[test]
fn poster_mode_without_a_poster_surface_is_reported_as_unsupported() {
    let mut fake = Fake::pair();
    fake.no_surface = Some("needs the shell extension".into());
    let mut d = Daemon::start(fake);
    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(d.ctrl.poster_request_result(), Ok(()));
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert!(!d.server().topology.has_overlapping_outputs());
    let reply = d.ctrl.poster_request_result().unwrap_err();
    assert_eq!(
        reply,
        format!("{UNSUPPORTED_PREFIX}needs the shell extension")
    );
    let status = d.ctrl.status(Instant::now());
    assert_eq!(
        status.poster_error.as_deref(),
        Some("needs the shell extension")
    );

    // The extension was switched on: the periodic check picks it up.
    d.server().no_surface = None;
    d.ctrl.check_artwork_reload(false).unwrap();
    assert_eq!(d.ctrl.poster_request_result(), Ok(()));
    assert_eq!(d.ctrl.status(Instant::now()).poster_error, None);
}

#[test]
fn the_only_visible_screen_is_never_covered() {
    // The configured primary is a closed laptop panel, or it is not there at all.
    let mut d = Daemon::start_with(Fake::pair(), EXPLICIT);
    d.externally(|f| f.switch_off("eDP-1"));
    assert!(d.server().curtains.is_empty());
    assert_eq!(d.server().jail, None);

    let mut d = Daemon::start_with(Fake::pair(), EXPLICIT);
    d.server().unplug("eDP-1");
    assert!(d.ctrl.on_topology_changed().is_err());
    assert!(d.server().curtains.is_empty());
    d.ctrl.check_artwork_reload(false).unwrap();
    assert!(
        d.server().curtains.is_empty(),
        "the periodic check must not bring it back"
    );

    // Automatic roles pick the screen that is on.
    let mut fake = Fake::pair();
    fake.switch_off("eDP-1");
    fake.out("eDP-1").is_primary = false;
    let mut d = Daemon::start(fake);
    assert_ne!(d.server().covered(), ["HDMI-1"]);
}

#[test]
fn a_display_server_that_keeps_refusing_is_not_hammered() {
    let mut d = Daemon::start(Fake::pair());
    d.server().refuse = true;
    let t0 = Instant::now();
    let mut meeting = Processes(vec!["meeting".into()]);
    let failures = (0..120)
        .filter(|s| {
            let now = t0 + Duration::from_secs(*s);
            d.ctrl.poll_triggers(&mut meeting, now).is_err()
        })
        .count();
    assert!(
        (4..=8).contains(&failures),
        "{failures} attempts in two minutes"
    );
    // Once it cooperates the transition still happens.
    d.server().refuse = false;
    d.ctrl
        .poll_triggers(&mut meeting, t0 + Duration::from_secs(300))
        .unwrap();
    assert_eq!(d.ctrl.effective_mode(), EffectiveMode::Mirror);
}

// --- Roles and origins --------------------------------------------------------------------------

#[test]
fn a_guessed_primary_is_kept_by_name_when_outputs_move() {
    let mut fake = Fake::pair();
    (fake.primary_is_guessed, fake.negative_origin) = (true, true);
    fake.arrange("HDMI-1", 2, (-1920, 0));
    let before = fake.layout();
    let mut d = Daemon::start(fake);
    assert_eq!(
        (d.server().changes, d.server().covered()),
        (0, vec!["HDMI-1"])
    );

    d.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    d.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(d.server().layout(), before, "negative coordinates are kept");

    // The user swaps the outputs, so the one at (0, 0) is the other one now.
    d.externally(|f| {
        f.arrange("HDMI-1", 2, (0, 0));
        f.arrange("eDP-1", 0, (1920, 0));
        f.out("eDP-1").is_primary = false;
        f.out("HDMI-1").is_primary = true;
    });
    assert_eq!(d.server().covered(), ["HDMI-1"]);
}

#[test]
fn a_real_primary_change_moves_the_curtain() {
    let mut d = Daemon::start(Fake::pair());
    d.externally(|f| {
        f.out("eDP-1").is_primary = false;
        f.out("HDMI-1").is_primary = true;
    });
    assert_eq!(d.server().covered(), ["eDP-1"]);
    assert_eq!(d.server().jail, Some(Rect::new(1920, 0, 3840, 2160)));
}

// --- P7: refresh rates --------------------------------------------------------------------------

#[test]
fn an_unknown_output_gets_its_preferred_mode_unless_that_is_above_the_cap() {
    // Largest mode within the cap is not what the panel prefers.
    let mut fake = Fake::pair();
    fake.topology.outputs[1] = output(2, "HDMI-1", &[(FHD, 30.0), (UHD, 24.0)], None);
    let mut d = Daemon::start(fake);
    assert_eq!(d.server().refresh("HDMI-1"), 30.0);

    let mut fake = Fake::pair();
    fake.switch_off("HDMI-1");
    let mut d = Daemon::start(fake);
    assert_eq!(
        d.server().refresh("HDMI-1"),
        30.0,
        "preferred mode is above the cap"
    );
}

// --- State file ---------------------------------------------------------------------------------

#[test]
fn a_state_file_of_another_version_is_kept_aside_and_not_used() {
    let mut d = Daemon::prepare(Fake::pair(), "");
    fs::create_dir_all(d.state.parent().unwrap()).unwrap();
    fs::write(
        &d.state,
        r#"{"version":2,"effective_mode":"mirror","layout":[]}"#,
    )
    .unwrap();
    assert!(matches!(
        load_state(&d.state),
        Err(StateError::UnsupportedVersion { found: 2, .. })
    ));
    d.ctrl.startup(&mut idle(), Instant::now()).unwrap();
    assert_eq!(d.server().changes, 0);
    let kept = fs::read_to_string(d.state.with_extension("json.unreadable")).unwrap();
    assert!(kept.contains("\"version\":2"));
    assert_eq!(d.saved().version, 1);
}

#[test]
fn a_failed_save_leaves_the_previous_state_and_no_temporary_file() {
    let dir = TempDir::new().unwrap();
    // A directory in place of the file makes the final rename fail.
    let path = dir.path().join("state.json");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("occupied"), "").unwrap();
    let state = PersistedState::new(EffectiveMode::Poster, ControlMode::Auto, None);
    assert!(save_state(&path, &state).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
