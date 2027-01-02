use std::process::{Command, Stdio};

use perdeon::core::types::{ROTATION_270_BIT, ROTATION_90_BIT};
use perdeon::platform::{list_running_processes_platform, topology_from_native_displays};
use perdeon_native::{
    clamp_point_to_allowed_rects, format_windows_run_command, macos_rotation_to_degrees,
    rgba_to_bgra, windows_orientation_to_degrees, NativeDisplay, NativeRect,
};

#[test]
fn native_display_conversion_and_win32_helpers_work_cross_platform() {
    let displays = vec![
        NativeDisplay {
            id: r"\\.\DISPLAY1".into(),
            numeric_id: 1,
            name: "DISPLAY1".into(),
            connected: true,
            is_primary: true,
            bounds: NativeRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            refresh_hz: 60.0,
            scale_factor: 1.25,
            rotation_degrees: windows_orientation_to_degrees(0),
            is_mirrored: false,
        },
        NativeDisplay {
            id: r"\\.\DISPLAY2".into(),
            numeric_id: 2,
            name: "DISPLAY2".into(),
            connected: true,
            is_primary: false,
            bounds: NativeRect {
                x: 1920,
                y: 0,
                width: 2160,
                height: 3840,
            },
            refresh_hz: 30.0,
            scale_factor: 1.5,
            rotation_degrees: windows_orientation_to_degrees(1),
            is_mirrored: false,
        },
        NativeDisplay {
            id: r"\\.\DISPLAY3".into(),
            numeric_id: 3,
            name: "DISPLAY3".into(),
            connected: true,
            is_primary: false,
            bounds: NativeRect {
                x: 4080,
                y: 0,
                width: 1080,
                height: 1920,
            },
            refresh_hz: 60.0,
            scale_factor: 1.0,
            rotation_degrees: windows_orientation_to_degrees(3),
            is_mirrored: false,
        },
    ];

    let topo = topology_from_native_displays(displays);
    assert_eq!(topo.outputs.len(), 3);
    assert!(topo.outputs[0].is_primary);
    assert_eq!(topo.outputs[1].rotation, ROTATION_90_BIT);
    assert_eq!(topo.outputs[2].rotation, ROTATION_270_BIT);
    assert_eq!(topo.screen_width, 4080 + 1080);
    assert_eq!(topo.screen_height, 3840);

    // RGBA -> BGRA DIB pixel packing
    assert_eq!(rgba_to_bgra(&[10, 20, 30, 255]), vec![30, 20, 10, 255]);

    // HKCU\Run command escaping
    assert_eq!(
        format_windows_run_command(
            r"C:\Users\Alice Smith\AppData\Local\Perdeon\perdeon.exe",
            Some(r"C:\Users\Alice Smith\AppData\Roaming\Perdeon\config.toml")
        ),
        "\"C:\\Users\\Alice Smith\\AppData\\Local\\Perdeon\\perdeon.exe\" daemon --config \"C:\\Users\\Alice Smith\\AppData\\Roaming\\Perdeon\\config.toml\""
    );
}

#[test]
fn macos_rotation_and_multi_monitor_pointer_clamping_work_cross_platform() {
    assert_eq!(macos_rotation_to_degrees(0.0), 0);
    assert_eq!(macos_rotation_to_degrees(90.0), 90);
    assert_eq!(macos_rotation_to_degrees(180.0), 180);
    assert_eq!(macos_rotation_to_degrees(270.0), 270);
    assert_eq!(macos_rotation_to_degrees(-90.0), 270);

    let work_left = NativeRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let work_mid = NativeRect {
        x: 1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    // Inside either allowed work display -> None (do not warp!)
    assert_eq!(
        clamp_point_to_allowed_rects(500.0, 400.0, &[work_left, work_mid], work_left),
        None
    );
    assert_eq!(
        clamp_point_to_allowed_rects(2500.0, 400.0, &[work_left, work_mid], work_left),
        None
    );
    // Straying onto poster display at x=4000 -> clamps back to right edge of work_mid (3839)
    assert_eq!(
        clamp_point_to_allowed_rects(4000.0, 400.0, &[work_left, work_mid], work_left),
        Some((3839.0, 400.0))
    );
    // macOS stops the pointer less than a pixel before the end of a display, and reports places
    // between two pixels on the way from one to the next. Moving it there would make it tremble.
    for (x, y) in [(3839.99, 400.0), (1919.5, 400.0), (100.0, 1079.99)] {
        assert_eq!(
            clamp_point_to_allowed_rects(x, y, &[work_left, work_mid], work_left),
            None,
            "{x}, {y}"
        );
    }
    assert_eq!(
        clamp_point_to_allowed_rects(3840.0, 400.0, &[work_left, work_mid], work_left),
        Some((3839.0, 400.0))
    );
}

// ---------------------------------------------------------------------------
// Read-only calls into the real OS of the test host (nothing below changes it)
// ---------------------------------------------------------------------------

/// Process triggers depend on this listing: procfs, Toolhelp32 or libproc.
#[test]
fn native_process_listing_finds_a_live_child_process() {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("ping", &["-n", "60", "127.0.0.1"])
    } else {
        ("sleep", &["60"])
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // At exec, procfs can briefly return an empty cmdline. Triggers poll too.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let found = loop {
        let names = list_running_processes_platform();
        if names.iter().any(|name| {
            let stem = name.to_ascii_lowercase();
            stem.strip_suffix(".exe").unwrap_or(&stem) == program
        }) {
            break true;
        }
        if std::time::Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(found, "{program} was not listed within two seconds");
}

/// A trigger process that started long before Perdeon must be seen as well, so the listing has to
/// cover (nearly) everything `ps` reports for this user, not just the most recent processes.
#[cfg(target_os = "macos")]
#[test]
fn native_process_listing_covers_long_running_processes() {
    use std::collections::BTreeSet;

    fn ps_names() -> BTreeSet<String> {
        let out = Command::new("/bin/ps")
            .args(["-x", "-o", "comm="])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.trim().rsplit('/').next().map(str::to_owned))
            .collect()
    }

    // Compare only processes that lived through the whole listing.
    let before = ps_names();
    let listed: BTreeSet<String> = list_running_processes_platform().into_iter().collect();
    let after = ps_names();
    let stable: BTreeSet<_> = before.intersection(&after).cloned().collect();
    let missing: Vec<_> = stable.difference(&listed).collect();

    // `ps` may print argv[0] instead of the executable name (login shells), hence the tolerance.
    assert!(
        missing.len() * 4 <= stable.len(),
        "{} of {} running programs are missing from the listing: {missing:?}",
        missing.len(),
        stable.len()
    );
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[test]
fn native_display_query_describes_the_host_layout() {
    use perdeon::core::capabilities::DisplayServerKind;
    use perdeon::platform::{query_monitors_platform, runtime_capabilities};

    let expected = if cfg!(windows) {
        DisplayServerKind::WindowsWin32
    } else {
        DisplayServerKind::MacOsQuartz
    };
    assert_eq!(runtime_capabilities().display_server, expected);

    let topology = query_monitors_platform().unwrap();
    let primaries: Vec<_> = topology.outputs.iter().filter(|o| o.is_primary).collect();
    assert_eq!(
        primaries.len(),
        1,
        "exactly one display must be primary: {topology:?}"
    );
    // Both systems define the primary display as the origin of the desktop.
    let origin = primaries[0].geometry.unwrap();
    assert_eq!((origin.x, origin.y), (0, 0));

    for output in &topology.outputs {
        let geometry = output.geometry.unwrap();
        assert!(!output.name.is_empty(), "{output:?}");
        assert!(geometry.width > 0 && geometry.height > 0, "{output:?}");
        assert!(
            output.current_mode.as_ref().unwrap().refresh_hz >= 1.0,
            "{output:?}"
        );
    }
}

/// The CCD layout is what mirroring is undone with, so it has to describe the same desktop as GDI,
/// read the same twice, and be accepted by Windows as it is.
#[cfg(target_os = "windows")]
#[test]
fn native_restore_point_matches_the_live_layout_and_could_be_applied() {
    use perdeon_native::placement::{layout_differences, same_monitors};
    use perdeon_native::win32::{query_displays, DisplayRestorePoint};

    let before = match DisplayRestorePoint::capture() {
        Ok(point) => point,
        // ERROR_ACCESS_DENIED in remote sessions, ERROR_NOT_SUPPORTED without a WDDM driver.
        Err(err) if err.contains("WIN32(5)") || err.contains("WIN32(50)") => {
            eprintln!("skipped: this session has no display configuration ({err})");
            return;
        }
        Err(err) => panic!("{err}"),
    };
    let displays = query_displays().unwrap();
    let layout = before.config().placements();
    assert_eq!(layout.len(), displays.len(), "{layout:?} {displays:?}");
    for shown in layout {
        // Virtual displays may not report a refresh rate; that is recorded as zero.
        if shown.refresh_mhz == 0 {
            eprintln!("no refresh rate reported for {shown:?}");
        } else {
            assert!(shown.refresh_mhz >= 1000, "{shown:?}");
        }
        assert!(shown.pixel_width > 0 && shown.pixel_height > 0, "{shown:?}");
        assert!(
            before.monitors().iter().any(|m| m.monitor == shown.display),
            "{shown:?} is not among the connected monitors {:?}",
            before.monitors()
        );
        assert!(
            displays.iter().any(|d| {
                (d.bounds.x, d.bounds.y, d.bounds.width, d.bounds.height)
                    == (shown.x, shown.y, shown.width, shown.height)
            }),
            "GDI does not know {shown:?}: {displays:?}"
        );
    }
    before.rehearse().unwrap();

    let after = DisplayRestorePoint::capture().unwrap();
    assert!(layout_differences(layout, after.config().placements()).is_empty());
    assert!(same_monitors(before.monitors(), after.monitors()));
}

/// The recorded modes and positions are staged in a real transaction, which is then cancelled.
#[cfg(target_os = "macos")]
#[test]
fn native_snapshot_matches_the_live_layout_and_could_be_applied() {
    use perdeon_native::macos::{capture_display_snapshot, query_displays, rehearse_restore};
    use perdeon_native::placement::layout_differences;

    let before = capture_display_snapshot().unwrap();
    let displays = query_displays().unwrap();
    assert_eq!(before.placements().len(), displays.len());
    for (shown, display) in before.placements().iter().zip(&displays) {
        assert_eq!(shown.display, display.id);
        assert_eq!(
            (shown.x, shown.y, shown.width, shown.height),
            (
                display.bounds.x,
                display.bounds.y,
                display.bounds.width,
                display.bounds.height
            )
        );
        assert!(shown.pixel_width > 0 && shown.pixel_height > 0, "{shown:?}");
        assert_eq!(shown.rotation_degrees, display.rotation_degrees);
    }
    rehearse_restore(&before).unwrap();

    let after = capture_display_snapshot().unwrap();
    assert!(layout_differences(before.placements(), after.placements()).is_empty());
}

/// Quitting without having mirrored anything must leave the user's arrangement alone.
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[test]
fn native_backend_starts_and_quits_without_touching_the_layout() {
    use perdeon::core::backend::DisplayBackend;
    #[cfg(target_os = "macos")]
    use perdeon::platform::macos_backend::MacOsDisplayBackend as Backend;
    #[cfg(target_os = "windows")]
    use perdeon::platform::windows_backend::WindowsDisplayBackend as Backend;

    let mut backend = Backend::connect().unwrap();
    let before = backend.query_topology().unwrap();
    backend.shutdown();
    let after = backend.query_topology().unwrap();
    let layout = |t: &perdeon::core::types::ScreenTopology| -> Vec<_> {
        t.outputs
            .iter()
            .map(|o| (o.name.clone(), o.geometry, o.rotation))
            .collect()
    };
    assert_eq!(layout(&before), layout(&after));
}
