//! Release candidate regressions of the Windows and macOS bridges. The rules both follow are plain
//! functions, so they are tested on every platform; calls into the real systems are covered by
//! `platform_bridges_tests` and by the unit tests inside `perdeon-native`.

use std::time::{Duration, Instant};

use perdeon::config::{Config, PosterOutputsSpec};
use perdeon::core::layout::{plan_mirror_layout, resolve_roles};
use perdeon::core::types::{LayoutPlan, Rect, ScreenTopology};
use perdeon::platform::{
    is_already_mirrored, mirror_targets, plan_deviations, topology_from_native_displays,
    working_outputs_beside_mirror,
};
use perdeon_native::placement::{
    current_target, displays_with_other_mode, has_mirrored_displays, layout_differences,
    mirrors_all_of, same_monitors, stable_display_names, DisplayPlacement, DisplaySet,
    MirrorAttempts, MirrorError, MonitorTarget, NameCandidate,
};
use perdeon_native::{NativeDisplay, NativeRect};

fn placement(display: &str, source: &str, x: i32, width: u32) -> DisplayPlacement {
    DisplayPlacement {
        display: display.into(),
        source: source.into(),
        x,
        y: 0,
        width,
        height: 1080,
        pixel_width: width,
        pixel_height: 1080,
        refresh_mhz: 60_000,
        rotation_degrees: 0,
    }
}

fn topology(displays: &[(&str, i32)]) -> ScreenTopology {
    let native = displays
        .iter()
        .enumerate()
        .map(|(i, (name, x))| NativeDisplay {
            id: (*name).into(),
            numeric_id: i as u32 + 1,
            name: (*name).into(),
            connected: true,
            is_primary: i == 0,
            bounds: NativeRect {
                x: *x,
                y: 0,
                width: 1920,
                height: 1080,
            },
            refresh_hz: 60.0,
            scale_factor: 1.0,
            rotation_degrees: 0,
            is_mirrored: false,
        })
        .collect();
    topology_from_native_displays(native)
}

fn mirror_plan(topology: &ScreenTopology, posters: &[&str]) -> LayoutPlan {
    let mut config = Config::default();
    config.general.poster_outputs =
        PosterOutputsSpec::Outputs(posters.iter().map(ToString::to_string).collect());
    let roles = resolve_roles(topology, &config).unwrap();
    plan_mirror_layout(topology, &roles).unwrap()
}

#[test]
fn mirroring_across_two_graphics_adapters_is_detected() {
    // Integrated and discrete GPU: different sources, but the same place on the desktop.
    let hybrid = [
        placement("panel", "a:0", 0, 1920),
        placement("tv", "b:0", 0, 1920),
    ];
    assert!(has_mirrored_displays(&hybrid));

    let one_adapter = [
        placement("panel", "a:0", 0, 1920),
        placement("tv", "a:0", 0, 1920),
    ];
    assert!(has_mirrored_displays(&one_adapter));

    let extended = [
        placement("panel", "a:0", 0, 1920),
        placement("tv", "b:0", -1920, 1920),
    ];
    assert!(!has_mirrored_displays(&extended));

    // Without a source mode the position is unknown, not (0, 0).
    let unknown = [
        placement("panel", "a:0", 0, 0),
        placement("tv", "b:0", 0, 0),
    ];
    assert!(!has_mirrored_displays(&unknown));
}

#[test]
fn a_mirror_counts_only_if_it_covers_exactly_the_displays_in_use() {
    let before = [
        placement("panel", "a:0", 0, 1920),
        placement("tv", "a:1", 1920, 1920),
    ];
    let mirrored = [
        placement("tv", "a:0", 0, 1920),
        placement("panel", "a:0", 0, 1920),
    ];
    assert!(mirrors_all_of(&mirrored, &before));
    assert!(!mirrors_all_of(&before, &before));
    // Windows dropped a display, or switched one on that the user had turned off.
    assert!(!mirrors_all_of(&mirrored[..1], &before));
    let mut with_extra = mirrored.to_vec();
    with_extra.push(placement("beamer", "a:0", 0, 1920));
    assert!(!mirrors_all_of(&with_extra, &before));
}

#[test]
fn a_restored_layout_is_compared_including_mode_refresh_and_rotation() {
    let before = [
        placement("panel", "a:0", 0, 1920),
        placement("tv", "a:1", 1920, 3840),
    ];
    assert!(layout_differences(&before, &before).is_empty());

    let mut slower = before.to_vec();
    slower[1].refresh_mhz = 30_000;
    assert_eq!(layout_differences(&before, &slower).len(), 1);
    assert_eq!(
        displays_with_other_mode(&before, &slower),
        vec![&before[1]],
        "only the TV needs its mode back"
    );

    let mut scaled = before.to_vec();
    scaled[0].pixel_width = 3840;
    assert_eq!(displays_with_other_mode(&before, &scaled).len(), 1);

    // 59.94 Hz comes back as 60000/1001 or 59940/1000, depending on the query.
    let mut same_rate = before.to_vec();
    same_rate[0].refresh_mhz = 60_010;
    assert!(layout_differences(&before, &same_rate).is_empty());

    let mut moved = before.to_vec();
    moved[1].x = -3840;
    moved[0].rotation_degrees = 90;
    assert_eq!(layout_differences(&before, &moved).len(), 2);
    assert!(displays_with_other_mode(&before, &moved).is_empty());

    assert_eq!(
        layout_differences(&before, &before[..1]),
        vec!["tv is off".to_string()]
    );
    assert_eq!(
        layout_differences(&before[..1], &before),
        vec!["tv is on".to_string()]
    );
}

#[test]
fn recorded_displays_are_found_again_after_the_adapter_ids_changed() {
    let target = |monitor: &str, adapter: u64, target_id: u32| MonitorTarget {
        monitor: monitor.into(),
        name: monitor.to_uppercase(),
        adapter,
        target_id,
    };
    let then = [target("panel", 0x1111, 0), target("tv", 0x1111, 5)];
    let now = [target("tv", 0x9999, 6), target("panel", 0x9999, 0)];

    assert!(same_monitors(&then, &now));
    assert_eq!(current_target((0x1111, 5), &then, &now), Some(&now[0]));
    assert_eq!(current_target((0x1111, 0), &then, &now), Some(&now[1]));
    assert_eq!(current_target((0x1111, 7), &then, &now), None);

    // A monitor plugged in since would be switched off by the recorded configuration.
    let with_new = [now[0].clone(), now[1].clone(), target("new", 0x9999, 7)];
    assert!(!same_monitors(&then, &with_new));
    assert!(!same_monitors(&then, &now[..1]));
}

#[test]
fn a_failed_mirror_blocks_the_same_displays_until_something_else_changes() {
    let set = |connected: &[&str], on: &[&str]| DisplaySet {
        connected: connected.iter().map(ToString::to_string).collect(),
        on: on.iter().map(ToString::to_string).collect(),
    };
    let both = set(&["panel", "tv"], &["panel", "tv"]);
    let failed = Err(MirrorError::Failed("no picture".into()));
    let start = Instant::now();
    let after = |seconds| start + Duration::from_secs(seconds);

    let mut attempts = MirrorAttempts::default();
    // Nothing went black, so there is no reason to wait: the session may just have been locked.
    let refused = Err(MirrorError::Refused("access denied".into()));
    attempts.record(both.clone(), &refused, start);
    assert!(attempts.check(&both).is_ok());

    attempts.record(both.clone(), &failed, start);
    assert!(attempts.check(&both).unwrap_err().contains("no picture"));
    // Another monitor, or one of the two switched off, is another situation.
    assert!(attempts
        .check(&set(&["panel", "tv", "beamer"], &["panel", "tv"]))
        .is_ok());
    assert!(attempts.check(&set(&["panel", "tv"], &["panel"])).is_ok());

    // The TV negotiates its signal again after the attempt, which is not the user's doing ...
    let panel = set(&["panel"], &["panel"]);
    attempts.displays_changed(&panel, after(3));
    attempts.displays_changed(&both, after(60));
    assert!(attempts.check(&both).is_err());
    // ... but pulling the cable later is.
    attempts.displays_changed(&panel, after(90));
    assert!(attempts.check(&both).is_ok());

    attempts.record(both.clone(), &failed, start);
    attempts.forget();
    assert!(attempts.check(&both).is_ok());
    attempts.record(both.clone(), &failed, start);
    attempts.record(both.clone(), &Ok(()), start);
    assert!(!attempts.has_failed());
}

#[test]
fn mirrored_displays_keep_the_names_the_user_configured() {
    let candidate = |monitor: &str, source: &str, spare: &[&str]| NameCandidate {
        monitor: monitor.into(),
        mirrored: true,
        source_name: source.into(),
        spare_names: spare.iter().map(ToString::to_string).collect(),
        friendly_name: "DELL U2720Q".into(),
    };
    let displays = [
        candidate("panel", "DISPLAY1", &["DISPLAY2", "DISPLAY3"]),
        candidate("tv", "DISPLAY1", &["DISPLAY2", "DISPLAY3"]),
    ];
    let remembered = [
        ("panel".to_string(), "DISPLAY1".to_string()),
        ("tv".to_string(), "DISPLAY3".to_string()),
    ];
    assert_eq!(
        stable_display_names(&displays, &remembered),
        ["DISPLAY1", "DISPLAY3"]
    );

    // Windows may let both show the surface that belonged to the other display before.
    let swapped = [displays[1].clone(), displays[0].clone()];
    assert_eq!(
        stable_display_names(&swapped, &remembered),
        ["DISPLAY3", "DISPLAY1"]
    );

    // After a crash nothing is remembered, and `poster_outputs = ["DISPLAY2"]` must still match.
    assert_eq!(
        stable_display_names(&displays, &[]),
        ["DISPLAY1", "DISPLAY2"]
    );

    let no_spare = [
        candidate("panel", "DISPLAY1", &[]),
        candidate("tv", "DISPLAY1", &[]),
        candidate("beamer", "DISPLAY1", &[]),
    ];
    assert_eq!(
        stable_display_names(&no_spare, &[]),
        ["DISPLAY1", "DELL U2720Q", "DISPLAY_CLONE_3"]
    );

    // A display that is not mirrored has its real name, whatever it was called earlier.
    let mut partly = displays.to_vec();
    partly.push(NameCandidate {
        mirrored: false,
        ..candidate("beamer", "DISPLAY4", &[])
    });
    let stale = [("beamer".to_string(), "DISPLAY2".to_string())];
    assert_eq!(
        stable_display_names(&partly, &stale),
        ["DISPLAY1", "DISPLAY2", "DISPLAY4"]
    );
}

#[test]
fn working_displays_are_not_part_of_the_mirror() {
    let live = topology(&[("DISPLAY1", 0), ("DISPLAY2", 1920), ("DISPLAY3", -1920)]);
    let plan = mirror_plan(&live, &["DISPLAY2"]);
    let targets: Vec<&str> = mirror_targets(&plan)
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(targets, ["DISPLAY2"]);
    assert_eq!(working_outputs_beside_mirror(&live, &plan), ["DISPLAY3"]);
    assert!(!is_already_mirrored(&live, &plan));

    let all = mirror_plan(&live, &["DISPLAY2", "DISPLAY3"]);
    assert_eq!(mirror_targets(&all).len(), 2);
    assert!(working_outputs_beside_mirror(&live, &all).is_empty());

    // The user duplicated two of three displays in the system settings.
    let mirrored = topology(&[("DISPLAY1", 0), ("DISPLAY2", 0), ("DISPLAY3", 1920)]);
    let plan = mirror_plan(&mirrored, &["DISPLAY2"]);
    assert!(is_already_mirrored(&mirrored, &plan));
}

#[test]
fn an_inexact_recovery_is_reported_relative_to_the_primary() {
    let live = topology(&[("DISPLAY1", 0), ("DISPLAY2", 1920)]);
    let mut plan = mirror_plan(&live, &["DISPLAY2"]);
    let place = |plan: &mut LayoutPlan, i: usize, x: i16| {
        plan.outputs[i].x = x;
        plan.outputs[i].width = 1920;
        plan.outputs[i].height = 1080;
    };
    // Same arrangement, although the plan does not start at the primary.
    place(&mut plan, 0, 100);
    place(&mut plan, 1, 2020);
    assert!(plan_deviations(&live, &plan).is_empty());

    place(&mut plan, 1, -1820);
    let deviations = plan_deviations(&live, &plan);
    assert_eq!(
        deviations,
        [format!(
            "DISPLAY2 is {} instead of {}",
            Rect::new(1920, 0, 1920, 1080),
            Rect::new(-1920, 0, 1920, 1080)
        )]
    );
}

/// Windows duplicates every display at once. Refusing happens before anything is touched.
#[cfg(target_os = "windows")]
#[test]
fn mirroring_is_refused_while_an_extra_working_display_is_on() {
    use perdeon::core::backend::DisplayBackend;
    use perdeon::platform::windows_backend::WindowsDisplayBackend;

    let live = topology(&[("DISPLAY1", 0), ("DISPLAY2", 1920), ("DISPLAY3", 3840)]);
    let plan = mirror_plan(&live, &["DISPLAY2"]);
    let mut backend = WindowsDisplayBackend::connect().unwrap();
    let error = backend
        .apply_layout_for_mirror(&live, &plan)
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("UNSUPPORTED_CAPABILITY: "), "{error}");
    assert!(error.contains("DISPLAY3"), "{error}");
}
