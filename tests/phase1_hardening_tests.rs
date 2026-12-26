use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Result};
use perdeon::config::{AutomationPolicy, Config, PointerPolicy, PosterConfig};
use perdeon::core::backend::{DisplayBackend, PendingArtworkJob};
use perdeon::core::layout::{
    is_layout_satisfied, plan_mirror_layout, plan_poster_layout, resolve_roles,
};
use perdeon::core::types::{
    DisplaySnapshot, EffectiveMode, JailBackendKind, LayoutPlan, ModeInfo, OutputInfo, Rect,
    RequestedMode, ScreenTopology, ROTATION_270_BIT, ROTATION_90_BIT,
};
use perdeon::install::{
    format_exec_path, install_user, is_ephemeral_binary_path, UserInstallPaths,
};
use perdeon::modes::ModeController;
use perdeon::poster::{ArtworkSignature, ComposedPoster};
use perdeon::state::InstanceLock;
use perdeon::triggers::{scan_proc_dir_with_uid, CachedProcfsScanner, ProcessScanner};
use tempfile::TempDir;

struct StaticScanner(Vec<String>);
impl ProcessScanner for StaticScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        self.0
            .iter()
            .filter(|p| watched.contains(p))
            .cloned()
            .collect()
    }
}

struct HardeningFakeBackend {
    topology: ScreenTopology,
    poster_windows: Vec<(String, Rect)>,
    jail_active: bool,
    jail_policy: PointerPolicy,
    jail_allowed: Vec<Rect>,
    jail_blocked: Vec<Rect>,
    fail_next_mirror: bool,
    strict_guard: bool,
    evacuate_windows: bool,
    applied_composed_count: usize,
}

impl HardeningFakeBackend {
    fn two_monitor() -> Self {
        let fhd = ModeInfo {
            id: 10,
            width: 1920,
            height: 1080,
            refresh_hz: 60.0,
        };
        let uhd = ModeInfo {
            id: 20,
            width: 3840,
            height: 2160,
            refresh_hz: 30.0,
        };
        let fhd2 = ModeInfo {
            id: 21,
            width: 1920,
            height: 1080,
            refresh_hz: 60.0,
        };
        Self {
            topology: ScreenTopology {
                screen_width: 5760,
                screen_height: 2160,
                min_width: 320,
                max_width: 16384,
                min_height: 200,
                max_height: 16384,
                outputs: vec![
                    OutputInfo {
                        id: 1,
                        name: "eDP-1".into(),
                        connected: true,
                        is_primary: true,
                        crtc: Some(100),
                        geometry: Some(Rect::new(0, 0, 1920, 1080)),
                        current_mode: Some(fhd.clone()),
                        preferred_mode: Some(fhd.clone()),
                        available_modes: vec![fhd],
                        available_crtcs: vec![100, 101],
                        rotation: 1,
                        mm_width: 310,
                        mm_height: 174,
                    },
                    OutputInfo {
                        id: 2,
                        name: "HDMI-2".into(),
                        connected: true,
                        is_primary: false,
                        crtc: Some(101),
                        geometry: Some(Rect::new(1920, 0, 3840, 2160)),
                        current_mode: Some(uhd.clone()),
                        preferred_mode: Some(uhd.clone()),
                        available_modes: vec![uhd, fhd2],
                        available_crtcs: vec![100, 101],
                        rotation: 1,
                        mm_width: 620,
                        mm_height: 340,
                    },
                ],
            },
            poster_windows: Vec::new(),
            jail_active: false,
            jail_policy: PointerPolicy::Disabled,
            jail_allowed: Vec::new(),
            jail_blocked: Vec::new(),
            fail_next_mirror: false,
            strict_guard: false,
            evacuate_windows: false,
            applied_composed_count: 0,
        }
    }
}

impl DisplayBackend for HardeningFakeBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology> {
        Ok(self.topology.clone())
    }

    fn apply_layout_for_mirror(
        &mut self,
        _topology: &ScreenTopology,
        _plan: &LayoutPlan,
    ) -> Result<bool> {
        if self.fail_next_mirror {
            self.fail_next_mirror = false;
            bail!("Simulated SetCrtcConfig failure");
        }
        self.poster_windows.clear();
        Ok(true)
    }

    fn apply_layout_for_poster(
        &mut self,
        _topology: &ScreenTopology,
        _plan: &LayoutPlan,
    ) -> Result<bool> {
        Ok(false)
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        _poster_cfg: &PosterConfig,
        _force_redraw: bool,
    ) -> Result<()> {
        self.poster_windows = targets.to_vec();
        Ok(())
    }

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        _force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        self.poster_windows = targets.to_vec();
        let sig = ArtworkSignature::capture(poster_cfg);
        Ok(targets
            .iter()
            .map(|(_, g)| PendingArtworkJob {
                width: g.width,
                height: g.height,
                poster_cfg: poster_cfg.clone(),
                signature: sig.clone(),
            })
            .collect())
    }

    fn apply_composed_poster(&mut self, _composed: ComposedPoster) -> Result<()> {
        self.applied_composed_count += 1;
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.poster_windows.clear();
    }

    fn enable_pointer_jail(&mut self, primary: Rect, _screen: (u16, u16)) -> Result<()> {
        self.jail_active = true;
        self.jail_policy = PointerPolicy::PrimaryOnly;
        self.jail_allowed = vec![primary];
        Ok(())
    }

    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        _primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        _screen: (u16, u16),
    ) -> Result<()> {
        self.jail_active = policy != PointerPolicy::Disabled;
        self.jail_policy = policy;
        self.jail_allowed = allowed_rects.to_vec();
        self.jail_blocked = blocked_rects.to_vec();
        Ok(())
    }

    fn disable_pointer_jail(&mut self) {
        self.jail_active = false;
        self.jail_policy = PointerPolicy::Disabled;
    }

    fn poll_pointer_jail(&mut self) {}

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        if self.jail_active {
            (true, JailBackendKind::XFixes, 1)
        } else {
            (false, JailBackendKind::Disabled, 0)
        }
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.poster_windows.is_empty()
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        self.poster_windows.iter().map(|(n, _)| n.clone()).collect()
    }

    fn set_window_guard(&mut self, strict: bool, evacuate: bool, _primary: Option<Rect>) {
        self.strict_guard = strict;
        self.evacuate_windows = evacuate;
    }

    fn shutdown(&mut self) {
        self.disable_pointer_jail();
        self.close_all_poster_windows();
    }
}

#[test]
fn mirror_failure_restores_pointer_jail_and_strict_guard() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let cfg = Config::parse_str(
        r#"
[general]
primary = "eDP-1"
poster_outputs = ["HDMI-2"]
pointer_jail = true

[poster]
background = ""
protection_mode = "strict"
"#,
    )
    .unwrap();

    let mut backend = HardeningFakeBackend::two_monitor();
    backend.fail_next_mirror = true;
    let mut ctrl = ModeController::new(cfg, backend, state_path, false);
    ctrl.startup(&mut StaticScanner(vec![]), Instant::now())
        .unwrap();

    assert!(ctrl.backend().jail_active);
    assert!(ctrl.backend().strict_guard);
    assert!(ctrl.backend().evacuate_windows);

    let err = ctrl.set_mode(RequestedMode::Mirror);
    assert!(err.is_err());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(
        ctrl.backend().jail_active,
        "Pointer jail MUST be restored when mirror transition fails"
    );
    assert!(
        ctrl.backend().strict_guard,
        "Strict window guard MUST be restored when mirror transition fails"
    );
    assert!(!ctrl.backend().poster_windows.is_empty());
}

/// XFixes barrier geometry is X11 only; the cross-platform clamp is in `platform_bridges_tests`.
#[cfg(target_os = "linux")]
#[test]
fn three_monitor_block_poster_policy_keeps_second_work_monitor_free_and_one_way() {
    use perdeon::core::types::BarrierDirectionMask;
    use perdeon::x11::xfixes::compute_barriers_for_policy;

    // Desk layout: eDP-1 (0..1920) + DP-1 (1920..3840) are working monitors; HDMI-2 (3840..7680) is poster.
    let primary = Rect::new(0, 0, 1920, 1080);
    let work2 = Rect::new(1920, 0, 1920, 1080);
    let poster = Rect::new(3840, 0, 3840, 2160);
    let allowed = vec![primary, work2];
    let blocked = vec![poster];

    let barriers = compute_barriers_for_policy(
        PointerPolicy::BlockPosterOutputs,
        primary,
        &allowed,
        &blocked,
        (7680, 2160),
    );

    // Must NOT place any barrier at x=1920 (seam between eDP-1 and DP-1 must stay open!).
    assert!(
        barriers.iter().all(|b| b.x1 != 1920),
        "3-monitor desk must not block seam between two working monitors: {barriers:?}"
    );
    // Must place a one-way barrier at x=3840 allowing -X (escape back to DP-1) and blocking +X entry!
    assert_eq!(barriers.len(), 1);
    assert_eq!(barriers[0].x1, 3840);
    assert_eq!(barriers[0].x2, 3840);
    assert_eq!(
        barriers[0].allowed_directions,
        BarrierDirectionMask::ALLOW_NEGATIVE_X
    );

    // PrimaryOnly policy DOES seal primary at x=1920 (and y=1080), still one-way inward.
    let strict_barriers = compute_barriers_for_policy(
        PointerPolicy::PrimaryOnly,
        primary,
        &allowed,
        &blocked,
        (7680, 2160),
    );
    assert!(strict_barriers
        .iter()
        .any(|b| b.x1 == 1920 && b.allowed_directions == BarrierDirectionMask::ALLOW_NEGATIVE_X));
}

#[test]
fn rotated_portrait_monitors_swap_effective_dimensions_in_planner() {
    let edp_mode = ModeInfo {
        id: 1,
        width: 1920,
        height: 1080,
        refresh_hz: 60.0,
    };
    let portrait_mode = ModeInfo {
        id: 2,
        width: 2560,
        height: 1440,
        refresh_hz: 60.0,
    };
    let topo = ScreenTopology {
        screen_width: 3360, // 1920 + 1440 (rotated 90°!)
        screen_height: 2560,
        min_width: 320,
        max_width: 16384,
        min_height: 200,
        max_height: 16384,
        outputs: vec![
            OutputInfo {
                id: 1,
                name: "eDP-1".into(),
                connected: true,
                is_primary: true,
                crtc: Some(10),
                geometry: Some(Rect::new(0, 0, 1920, 1080)),
                current_mode: Some(edp_mode.clone()),
                preferred_mode: Some(edp_mode.clone()),
                available_modes: vec![edp_mode],
                available_crtcs: vec![10, 11],
                rotation: 1,
                mm_width: 310,
                mm_height: 174,
            },
            OutputInfo {
                id: 2,
                name: "DP-1".into(),
                connected: true,
                is_primary: false,
                crtc: Some(11),
                // Portrait rotated 90° -> effective geometry is 1440x2560!
                geometry: Some(Rect::new(1920, 0, 1440, 2560)),
                current_mode: Some(portrait_mode.clone()),
                preferred_mode: Some(portrait_mode.clone()),
                available_modes: vec![portrait_mode],
                available_crtcs: vec![10, 11],
                rotation: ROTATION_90_BIT,
                mm_width: 600,
                mm_height: 340,
            },
        ],
    };

    let cfg = Config::default();
    let roles = resolve_roles(&topo, &cfg).unwrap();
    let snap = DisplaySnapshot::capture(&topo);
    let poster_plan = plan_poster_layout(&topo, &roles, &cfg.mirror, Some(&snap)).unwrap();
    assert_eq!(poster_plan.screen_width, 3360);
    assert_eq!(poster_plan.screen_height, 2560);
    let dp = poster_plan
        .outputs
        .iter()
        .find(|o| o.name == "DP-1")
        .unwrap();
    assert_eq!((dp.width, dp.height), (1440, 2560));
    assert!(is_layout_satisfied(&topo, &poster_plan));

    // Also test 270° rotated primary in mirror mode!
    let mut rotated_primary = topo.clone();
    rotated_primary.outputs[0].rotation = ROTATION_270_BIT;
    rotated_primary.outputs[0].geometry = Some(Rect::new(0, 0, 1080, 1920));
    let roles2 = resolve_roles(&rotated_primary, &cfg).unwrap();
    let mirror_plan = plan_mirror_layout(&rotated_primary, &roles2).unwrap();
    let p_plan = mirror_plan
        .outputs
        .iter()
        .find(|o| o.name == "eDP-1")
        .unwrap();
    assert_eq!((p_plan.width, p_plan.height), (1080, 1920));
}

#[test]
fn procfs_uid_filtering_blocks_other_users_and_catches_delayed_fork_exec_and_scripts() {
    let fake_proc = TempDir::new().unwrap();

    // PID 1001: owned by UID 1000 -> matches
    let p_mine = fake_proc.path().join("1001");
    fs::create_dir(&p_mine).unwrap();
    fs::write(p_mine.join("comm"), "remmina\n").unwrap();
    fs::write(
        p_mine.join("status"),
        "Name:\tremmina\nUid:\t1000\t1000\t1000\t1000\n",
    )
    .unwrap();

    // PID 1002: owned by UID 2000 (another user on multi-user host) -> MUST BE IGNORED!
    let p_other = fake_proc.path().join("1002");
    fs::create_dir(&p_other).unwrap();
    fs::write(p_other.join("comm"), "xfreerdp3\n").unwrap();
    fs::write(
        p_other.join("status"),
        "Name:\txfreerdp3\nUid:\t2000\t2000\t2000\t2000\n",
    )
    .unwrap();

    // PID 1003: owned by UID 1000, launched via python3 interpreter wrapper!
    let p_py = fake_proc.path().join("1003");
    fs::create_dir(&p_py).unwrap();
    fs::write(p_py.join("comm"), "python3\n").unwrap();
    fs::write(
        p_py.join("cmdline"),
        b"/usr/bin/python3\0-u\0/opt/viewer/remote-presenter.py\0",
    )
    .unwrap();
    fs::write(
        p_py.join("status"),
        "Name:\tpython3\nUid:\t1000\t1000\t1000\t1000\n",
    )
    .unwrap();

    let watched = vec![
        "remmina".to_string(),
        "xfreerdp3".to_string(),
        "remote-presenter.py".to_string(),
    ];

    let matches = scan_proc_dir_with_uid(fake_proc.path(), &watched, None, Some(1000));
    assert_eq!(
        matches,
        vec!["remmina".to_string(), "remote-presenter.py".to_string()],
        "Other user's UID 2000 process must not trigger mirror!"
    );

    // Delayed fork->exec over 5 ticks (previously missed after 2 ticks!)
    fs::write(
        fake_proc.path().join("loadavg"),
        "0.10 0.10 0.10 1/50 3000\n",
    )
    .unwrap();
    let mut cached =
        CachedProcfsScanner::with_uid_filter(fake_proc.path().to_path_buf(), None, Some(1000));
    let _ = cached.running_matches(&watched);

    let p_slow = fake_proc.path().join("3001");
    fs::create_dir(&p_slow).unwrap();
    fs::write(p_slow.join("comm"), "sh\n").unwrap();
    fs::write(p_slow.join("status"), "Uid:\t1000\t1000\t1000\t1000\n").unwrap();
    fs::write(
        fake_proc.path().join("loadavg"),
        "0.10 0.10 0.10 1/51 3001\n",
    )
    .unwrap();

    // 4 ticks pass while launcher prepares environment before exec
    for _ in 0..4 {
        let m = cached.running_matches(&watched);
        assert!(!m.contains(&"xfreerdp3".to_string()));
    }
    // Tick 5: process execs xfreerdp3 -> still caught immediately via 6-tick young_pids window!
    fs::write(p_slow.join("comm"), "xfreerdp3\n").unwrap();
    let m5 = cached.running_matches(&watched);
    assert!(
        m5.contains(&"xfreerdp3".to_string()),
        "Delayed fork->exec on tick 5 must be caught without waiting for full scan"
    );
}

#[test]
fn config_save_preserves_comments_supports_rollback_and_recovers_corrupt() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    let initial = r##"# My precious top comment
[general]
# Keep this display note!
primary = "eDP-1"
pointer_jail = true

[poster]
background = ""
background_color = "#101014"
"##;
    fs::write(&cfg_path, initial).unwrap();

    let mut cfg = Config::load(&cfg_path).unwrap();
    cfg.mirror.grace_ms = 3500;
    cfg.save(&cfg_path).unwrap();

    let saved_text = fs::read_to_string(&cfg_path).unwrap();
    assert!(
        saved_text.contains("# My precious top comment"),
        "Top comment was lost:\n{saved_text}"
    );
    assert!(
        saved_text.contains("# Keep this display note!"),
        "Inline section comment was lost:\n{saved_text}"
    );
    assert_eq!(Config::load(&cfg_path).unwrap().mirror.grace_ms, 3500);

    // Rollback restores prior config before grace_ms edit!
    let rolled = Config::rollback(&cfg_path).unwrap().config;
    assert_eq!(rolled.mirror.grace_ms, 2000);
    assert_eq!(Config::load(&cfg_path).unwrap().mirror.grace_ms, 2000);

    // Corrupt config recovery backs up broken file instead of destroying it!
    fs::write(&cfg_path, "[general\nbroken = === toml").unwrap();
    let recovered = Config::load_or_recover_corrupt(&cfg_path).unwrap();
    let report = recovered.expect_err("corrupt TOML must return recovery report");
    assert!(report.backup_path.is_file());
    assert!(fs::read_to_string(&report.backup_path)
        .unwrap()
        .contains("broken = === toml"));
}

#[test]
fn instance_lock_is_race_free_and_does_not_unlink_file_on_drop() {
    let dir = TempDir::new().unwrap();
    let lock_path = dir.path().join("perdeon.lock");

    let lock1 = InstanceLock::acquire(&lock_path).unwrap();
    assert!(lock_path.is_file());
    assert!(
        InstanceLock::acquire(&lock_path).is_err(),
        "Second instance must be rejected while first holds lock"
    );

    drop(lock1);
    assert!(
        lock_path.is_file(),
        "Lock file must NOT be unlinked in Drop (prevents flock TOCTOU race)"
    );

    let _lock2 = InstanceLock::acquire(&lock_path)
        .expect("Re-acquiring lock after clean drop must succeed immediately");
}

#[test]
fn automation_policy_confirm_and_disabled_prevent_unexpected_mirroring() {
    let dir = TempDir::new().unwrap();
    let mut cfg = Config::default();
    cfg.triggers.policy = AutomationPolicy::Confirm;

    let mut ctrl = ModeController::new(
        cfg,
        HardeningFakeBackend::two_monitor(),
        dir.path().join("state.json"),
        false,
    );
    let t0 = Instant::now();
    ctrl.startup(&mut StaticScanner(vec![]), t0).unwrap();

    // Trigger fires in Confirm mode -> stays in Poster, sets pending_mirror_confirmation!
    let changed = ctrl
        .poll_triggers(&mut StaticScanner(vec!["remmina".into()]), t0)
        .unwrap();
    assert!(!changed);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(ctrl.status(t0).pending_mirror_confirmation);

    // Disabled policy -> ignores trigger completely and does not even flag confirmation.
    let mut cfg2 = Config::default();
    cfg2.triggers.policy = AutomationPolicy::Disabled;
    assert_eq!(ctrl.reload_config(cfg2), None);
    assert!(!ctrl
        .poll_triggers(&mut StaticScanner(vec!["remmina".into()]), t0)
        .unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(!ctrl.status(t0).pending_mirror_confirmation);
}

#[test]
fn build_and_temp_binaries_are_ephemeral_but_installed_ones_are_not() {
    for ephemeral in [
        "/tmp/perdeon",
        "/var/tmp/perdeon",
        "/srv/src/perdeon/target/debug/perdeon",
        "/srv/src/perdeon/target/release/perdeon",
        r"D:\src\perdeon\target\debug\perdeon.exe",
        r"D:\src\perdeon\target\release\perdeon.exe",
    ] {
        assert!(
            is_ephemeral_binary_path(Path::new(ephemeral)),
            "{ephemeral} must be copied before autostart may reference it"
        );
    }
    for installed in [
        "/usr/bin/perdeon",
        "/Applications/Perdeon.app/Contents/MacOS/perdeon",
        r"C:\Program Files\Perdeon\perdeon.exe",
    ] {
        assert!(
            !is_ephemeral_binary_path(Path::new(installed)),
            "{installed} is a stable location"
        );
    }
}

#[test]
fn exec_paths_with_spaces_are_quoted() {
    assert_eq!(
        format_exec_path(Path::new("/opt/My Apps/perdeon")),
        "\"/opt/My Apps/perdeon\""
    );
    assert_eq!(
        format_exec_path(Path::new("/usr/bin/perdeon")),
        "/usr/bin/perdeon"
    );
}

/// Linux writes a systemd unit and macOS a LaunchAgent plist to the same `systemd_unit` path.
#[cfg(unix)]
#[test]
fn ephemeral_binary_install_copies_to_stable_bin() {
    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());

    // Simulate running from target/release/perdeon
    let fake_build = home.path().join("project/target/release/perdeon");
    fs::create_dir_all(fake_build.parent().unwrap()).unwrap();
    fs::write(&fake_build, b"ELF-mock-binary").unwrap();

    assert!(is_ephemeral_binary_path(&fake_build));
    install_user(&paths, &fake_build, false).unwrap();

    assert!(paths.stable_bin.is_file());
    let unit = fs::read_to_string(&paths.systemd_unit).unwrap();
    assert!(
        unit.contains(&paths.stable_bin.display().to_string()),
        "Autostart entry must point to stable ~/.local/bin/perdeon, not target/release:\n{unit}"
    );
    assert!(!unit.contains("target/release"));
}

/// Windows autostart is a live `HKCU\...\Run` value rather than a file, so this only inspects the
/// plan; the real registry round trip is the opt-in test in `config_tests`.
#[cfg(windows)]
#[test]
fn ephemeral_binary_install_plans_autostart_from_stable_bin() {
    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());
    let fake_build = home.path().join(r"project\target\release\perdeon.exe");
    fs::create_dir_all(fake_build.parent().unwrap()).unwrap();
    fs::write(&fake_build, b"MZ-mock-binary").unwrap();

    let plan = install_user(&paths, &fake_build, true).unwrap();
    let autostart = plan
        .iter()
        .find(|line| line.contains(r"CurrentVersion\Run\Perdeon"))
        .expect("plan must contain the autostart entry");
    assert!(
        autostart.ends_with(&paths.stable_bin.display().to_string()),
        "Autostart must point to the stable copy, not target\\release: {autostart}"
    );
    assert!(!paths.stable_bin.exists(), "dry run must not copy anything");
}

#[test]
fn nonblocking_artwork_schedules_jobs_and_applies_composed_poster() {
    let dir = TempDir::new().unwrap();
    let mut cfg = Config::default();
    let bg = dir.path().join("bg.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([30, 40, 50, 255]))
        .save(&bg)
        .unwrap();
    cfg.poster.background = bg.display().to_string();

    let mut ctrl = ModeController::new(
        cfg,
        HardeningFakeBackend::two_monitor(),
        dir.path().join("state.json"),
        false,
    );
    ctrl.set_nonblocking_artwork(true);
    ctrl.startup(&mut StaticScanner(vec![]), Instant::now())
        .unwrap();

    let jobs = ctrl.take_pending_artwork_jobs();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    let composed = perdeon::poster::compose_poster(
        u32::from(job.width),
        u32::from(job.height),
        &job.poster_cfg,
        job.signature.clone(),
    )
    .unwrap();
    ctrl.apply_composed_poster(composed).unwrap();
    assert_eq!(ctrl.backend().applied_composed_count, 1);
}
