use std::fs;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use perdeon::config::{Config, PosterConfig};
use perdeon::core::backend::DisplayBackend;
use perdeon::core::layout::is_layout_satisfied;
use perdeon::core::types::{
    ControlMode, DisplaySnapshot, EffectiveMode, JailBackendKind, LayoutPlan, ModeInfo, OutputInfo,
    Rect, RequestedMode, ScreenTopology,
};
use perdeon::modes::ModeController;
use perdeon::state::{load_state, save_state, PersistedState};
use perdeon::triggers::{scan_proc_dir, CachedProcfsScanner, ProcessScanner};
use tempfile::TempDir;

struct FakeScanner {
    running: Vec<String>,
}

impl FakeScanner {
    fn new(procs: &[&str]) -> Self {
        Self {
            running: procs.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

impl ProcessScanner for FakeScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        self.running
            .iter()
            .filter(|p| watched.contains(p))
            .cloned()
            .collect()
    }
}

struct FakeDisplayBackend {
    topology: ScreenTopology,
    poster_windows: Vec<(String, Rect)>,
    jail_active: bool,
    jail_primary: Option<Rect>,
    randr_mutations: usize,
    jail_rearm_count: usize,
    fail_next_mirror: bool,
    fail_poster_sync: bool,
}

impl FakeDisplayBackend {
    fn dual_4k_extended() -> Self {
        let edp = ModeInfo {
            id: 10,
            width: 1920,
            height: 1080,
            refresh_hz: 60.0,
        };
        let hdmi_4k60 = ModeInfo {
            id: 20,
            width: 3840,
            height: 2160,
            refresh_hz: 60.0,
        };
        let hdmi_4k30 = ModeInfo {
            id: 21,
            width: 3840,
            height: 2160,
            refresh_hz: 30.0,
        };
        let hdmi_fhd60 = ModeInfo {
            id: 22,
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
                        current_mode: Some(edp.clone()),
                        preferred_mode: Some(edp.clone()),
                        available_modes: vec![edp],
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
                        current_mode: Some(hdmi_4k30.clone()),
                        preferred_mode: Some(hdmi_4k60.clone()),
                        available_modes: vec![hdmi_4k60, hdmi_4k30, hdmi_fhd60],
                        available_crtcs: vec![100, 101, 102],
                        rotation: 1,
                        mm_width: 620,
                        mm_height: 340,
                    },
                ],
            },
            poster_windows: Vec::new(),
            jail_active: false,
            jail_primary: None,
            randr_mutations: 0,
            jail_rearm_count: 0,
            fail_next_mirror: false,
            fail_poster_sync: false,
        }
    }

    fn apply_plan_internal(&mut self, plan: &LayoutPlan) -> bool {
        if is_layout_satisfied(&self.topology, plan) {
            return false;
        }
        self.randr_mutations += 1;
        self.topology.screen_width = plan.screen_width;
        self.topology.screen_height = plan.screen_height;
        for planned in &plan.outputs {
            if let Some(out) = self
                .topology
                .outputs
                .iter_mut()
                .find(|o| o.id == planned.output_id)
            {
                out.is_primary = planned.is_primary;
                out.crtc = Some(planned.crtc);
                out.geometry = Some(Rect::new(
                    planned.x,
                    planned.y,
                    planned.width,
                    planned.height,
                ));
                out.current_mode = out
                    .available_modes
                    .iter()
                    .find(|m| m.id == planned.mode_id)
                    .cloned();
                out.rotation = planned.rotation;
            }
        }
        true
    }

    fn unplug_hdmi(&mut self) {
        if let Some(h) = self
            .topology
            .outputs
            .iter_mut()
            .find(|o| o.name == "HDMI-2")
        {
            h.connected = false;
            h.crtc = None;
            h.geometry = None;
            h.current_mode = None;
        }
        self.topology.screen_width = 1920;
        self.topology.screen_height = 1080;
    }

    fn replug_hdmi(&mut self) {
        if let Some(h) = self
            .topology
            .outputs
            .iter_mut()
            .find(|o| o.name == "HDMI-2")
        {
            h.connected = true;
            // Replugged without an active CRTC yet (realistic DRM hotplug state)
            h.crtc = None;
            h.geometry = None;
            h.current_mode = None;
        }
    }
}

impl DisplayBackend for FakeDisplayBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology> {
        Ok(self.topology.clone())
    }

    fn apply_layout_for_mirror(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        if self.fail_next_mirror {
            self.fail_next_mirror = false;
            bail!("Simüle edilmiş SetCrtcConfig hatası");
        }
        let changed = self.apply_plan_internal(plan);
        self.poster_windows.clear();
        Ok(changed)
    }

    fn apply_layout_for_poster(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        Ok(self.apply_plan_internal(plan))
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        _poster_cfg: &PosterConfig,
        _force_redraw: bool,
    ) -> Result<()> {
        if self.fail_poster_sync {
            bail!("Simüle edilmiş eksik arka plan görseli hatası");
        }
        self.poster_windows = targets.to_vec();
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.poster_windows.clear();
    }

    fn enable_pointer_jail(&mut self, primary: Rect, _screen: (u16, u16)) -> Result<()> {
        self.jail_active = true;
        self.jail_primary = Some(primary);
        Ok(())
    }

    fn rearm_pointer_jail(&mut self, primary: Rect, screen: (u16, u16)) -> Result<()> {
        self.jail_rearm_count += 1;
        self.disable_pointer_jail();
        self.enable_pointer_jail(primary, screen)
    }

    fn disable_pointer_jail(&mut self) {
        self.jail_active = false;
        self.jail_primary = None;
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

    fn shutdown(&mut self) {
        self.disable_pointer_jail();
        self.close_all_poster_windows();
    }
}

fn test_config() -> Config {
    Config::parse_str(
        r#"
[general]
primary = "eDP-1"
poster_outputs = ["HDMI-2"]
pointer_jail = true

[poster]
background = "/tmp/bg.jpg"

[mirror]
restore_mode = "snapshot"
max_refresh = 30
placement = "right_of_primary"
grace_ms = 2000

[triggers]
processes = ["xfreerdp3", "remmina"]
poll_ms = 500
session_timeout_min = 30
"#,
    )
    .unwrap()
}

#[test]
fn full_auto_lifecycle_with_grace_hysteresis_and_idempotency() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let backend = FakeDisplayBackend::dual_4k_extended();
    let mut ctrl = ModeController::new(test_config(), backend, state_path.clone(), false);

    let t0 = Instant::now();
    ctrl.startup(&mut FakeScanner::new(&[]), t0).unwrap();

    // Cold start on already-extended display: 0 RandR mutations, poster + jail active.
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(ctrl.backend().randr_mutations, 0);
    assert!(ctrl.backend().jail_active);
    assert_eq!(ctrl.backend().poster_windows.len(), 1);
    assert_eq!(
        ctrl.backend().poster_windows[0],
        ("HDMI-2".into(), Rect::new(1920, 0, 3840, 2160))
    );

    // Repeating poster mode is idempotent (0 extra RandR calls).
    ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(ctrl.backend().randr_mutations, 0);
    ctrl.set_mode(RequestedMode::Auto).unwrap();
    assert_eq!(ctrl.backend().randr_mutations, 0);

    // xfreerdp3 launches -> immediate switch to Mirror, jail off, poster windows closed.
    let t1 = t0 + Duration::from_millis(500);
    let changed = ctrl
        .poll_triggers(&mut FakeScanner::new(&["xfreerdp3"]), t1)
        .unwrap();
    assert!(changed);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
    assert!(!ctrl.backend().jail_active);
    assert!(ctrl.backend().poster_windows.is_empty());
    assert_eq!(ctrl.backend().topology.screen_width, 1920);
    assert_eq!(ctrl.backend().randr_mutations, 1);

    // xfreerdp3 exits -> stays in Mirror during grace_ms (2000 ms).
    let t2 = t1 + Duration::from_secs(1);
    assert!(!ctrl.poll_triggers(&mut FakeScanner::new(&[]), t2).unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    let t3 = t2 + Duration::from_millis(1500);
    assert!(!ctrl.poll_triggers(&mut FakeScanner::new(&[]), t3).unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    // Trigger reappears before grace ends (e.g. RDP reconnect) -> grace resets!
    let t4 = t2 + Duration::from_millis(1800);
    assert!(!ctrl
        .poll_triggers(&mut FakeScanner::new(&["xfreerdp3"]), t4)
        .unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    // Trigger exits again and full 2000 ms elapses -> restores 4K@30 + poster + jail!
    let t5 = t4 + Duration::from_millis(500);
    assert!(!ctrl.poll_triggers(&mut FakeScanner::new(&[]), t5).unwrap());
    let t6 = t5 + Duration::from_millis(2000);
    assert!(ctrl.poll_triggers(&mut FakeScanner::new(&[]), t6).unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(ctrl.backend().jail_active);
    assert_eq!(ctrl.backend().topology.screen_width, 5760);
    let hdmi = ctrl.backend().topology.find_output("HDMI-2").unwrap();
    assert_eq!(hdmi.geometry, Some(Rect::new(1920, 0, 3840, 2160)));
    assert!((hdmi.current_mode.as_ref().unwrap().refresh_hz - 30.0).abs() < 0.1);
}

#[test]
fn manual_mode_overrides_triggers_and_toggle_drops_auto() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut ctrl = ModeController::new(
        test_config(),
        FakeDisplayBackend::dual_4k_extended(),
        state_path,
        false,
    );
    let t0 = Instant::now();
    ctrl.startup(&mut FakeScanner::new(&[]), t0).unwrap();

    // Manual mirror stays in mirror even with zero triggers after long time.
    ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(ctrl.control_mode(), ControlMode::ManualMirror);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    let t1 = t0 + Duration::from_secs(60);
    assert!(!ctrl.poll_triggers(&mut FakeScanner::new(&[]), t1).unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    // Switching back to auto immediately applies trigger state (no triggers -> Poster).
    assert!(ctrl.set_mode(RequestedMode::Auto).unwrap());
    assert_eq!(ctrl.control_mode(), ControlMode::Auto);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);

    // Toggle switches Poster -> Mirror and leaves Auto.
    assert!(ctrl.toggle().unwrap());
    assert_eq!(ctrl.control_mode(), ControlMode::ManualMirror);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
}

#[test]
fn crash_recovery_after_sigkill_restores_snapshot_on_restart() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");

    // Simulate a live system left cloned at 1920x1080 because previous daemon died with SIGKILL in Mirror mode.
    let mut stuck_backend = FakeDisplayBackend::dual_4k_extended();
    let original_snap = DisplaySnapshot::capture(&stuck_backend.topology);
    save_state(
        &state_path,
        &PersistedState::new(
            EffectiveMode::Mirror,
            ControlMode::Auto,
            Some(original_snap),
        ),
    )
    .unwrap();

    // Put the live hardware into mirrored state (HDMI-2 at 0,0 1920x1080).
    stuck_backend.topology.screen_width = 1920;
    stuck_backend.topology.screen_height = 1080;
    let hdmi = stuck_backend
        .topology
        .outputs
        .iter_mut()
        .find(|o| o.name == "HDMI-2")
        .unwrap();
    hdmi.geometry = Some(Rect::new(0, 0, 1920, 1080));
    hdmi.current_mode = Some(ModeInfo {
        id: 22,
        width: 1920,
        height: 1080,
        refresh_hz: 60.0,
    });

    let mut recovered =
        ModeController::new(test_config(), stuck_backend, state_path.clone(), false);
    recovered
        .startup(&mut FakeScanner::new(&[]), Instant::now())
        .unwrap();

    assert_eq!(recovered.effective_mode(), EffectiveMode::Poster);
    assert_eq!(recovered.backend().topology.screen_width, 5760);
    let hdmi_after = recovered.backend().topology.find_output("HDMI-2").unwrap();
    assert_eq!(hdmi_after.geometry, Some(Rect::new(1920, 0, 3840, 2160)));
    assert!((hdmi_after.current_mode.as_ref().unwrap().refresh_hz - 30.0).abs() < 0.1);
    assert!(recovered.backend().jail_active);

    let saved = load_state(&state_path).unwrap().unwrap();
    assert_eq!(saved.effective_mode, EffectiveMode::Poster);
}

#[test]
fn hotplug_unplug_and_replug_keeps_primary_safe_and_restores_4k_poster() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut ctrl = ModeController::new(
        test_config(),
        FakeDisplayBackend::dual_4k_extended(),
        state_path,
        false,
    );
    ctrl.startup(&mut FakeScanner::new(&[]), Instant::now())
        .unwrap();

    // Enter mirror, then unplug HDMI-2 -> primary keeps running safely.
    ctrl.set_mode(RequestedMode::Mirror).unwrap();
    ctrl.backend_mut().unplug_hdmi();
    ctrl.on_topology_changed().unwrap();
    assert_eq!(
        ctrl.backend()
            .topology
            .find_output("eDP-1")
            .unwrap()
            .geometry,
        Some(Rect::new(0, 0, 1920, 1080))
    );

    // Return to poster and plug HDMI-2 back in -> restores 3840x2160@30 + poster + jail.
    ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert!(ctrl.backend().poster_windows.is_empty());

    ctrl.backend_mut().replug_hdmi();
    ctrl.on_topology_changed().unwrap();
    let hdmi = ctrl.backend().topology.find_output("HDMI-2").unwrap();
    assert_eq!(hdmi.geometry, Some(Rect::new(1920, 0, 3840, 2160)));
    assert!((hdmi.current_mode.as_ref().unwrap().refresh_hz - 30.0).abs() < 0.1);
    assert_eq!(ctrl.backend().poster_windows.len(), 1);
    assert!(ctrl.backend().jail_active);
}

#[test]
fn session_api_and_timeout_and_clean_shutdown_restore() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut ctrl = ModeController::new(
        test_config(),
        FakeDisplayBackend::dual_4k_extended(),
        state_path,
        false,
    );
    let t0 = Instant::now();
    ctrl.startup(&mut FakeScanner::new(&[]), t0).unwrap();

    // External SessionStarted switches to Mirror immediately.
    assert!(ctrl.session_started(t0).unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);

    // After 30 min timeout + 2000 ms grace, automatically returns to Poster!
    let t_timeout = t0 + Duration::from_secs(30 * 60 + 1);
    let _ = ctrl
        .poll_triggers(&mut FakeScanner::new(&[]), t_timeout)
        .unwrap();
    let t_after_grace = t_timeout + Duration::from_millis(2000);
    assert!(ctrl
        .poll_triggers(&mut FakeScanner::new(&[]), t_after_grace)
        .unwrap());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);

    // Enter mirror and trigger clean shutdown -> restores extended 4K layout and closes windows/jail.
    ctrl.set_mode(RequestedMode::Mirror).unwrap();
    ctrl.shutdown();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(ctrl.backend().topology.screen_width, 5760);
    assert!(!ctrl.backend().jail_active);
    assert!(ctrl.backend().poster_windows.is_empty());
}

#[test]
fn mirror_set_crtc_failure_leaves_primary_and_poster_state_safe() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut backend = FakeDisplayBackend::dual_4k_extended();
    backend.fail_next_mirror = true;
    let mut ctrl = ModeController::new(test_config(), backend, state_path, false);
    ctrl.startup(&mut FakeScanner::new(&[]), Instant::now())
        .unwrap();

    let err = ctrl.set_mode(RequestedMode::Mirror);
    assert!(err.is_err());
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(
        ctrl.backend()
            .topology
            .find_output("eDP-1")
            .unwrap()
            .geometry,
        Some(Rect::new(0, 0, 1920, 1080))
    );
}

#[test]
fn our_video_and_update_tools_do_not_trigger_screen_sharing() {
    let fake_proc = TempDir::new().unwrap();
    let process = |pid: u32, parent: u32, name: &str| {
        let dir = fake_proc.path().join(pid.to_string());
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("comm"), format!("{name}\n")).unwrap();
        fs::write(dir.join("stat"), format!("{pid} ({name}) S {parent}")).unwrap();
    };
    process(1001, 1, "perdeon");
    let tools = ["ffmpeg", "ffprobe", "ffplay", "curl"];
    let watched = tools.map(String::from);
    for (i, tool) in tools.iter().enumerate() {
        process(1010 + i as u32, 1001, tool);
    }
    assert!(scan_proc_dir(fake_proc.path(), &watched, None).is_empty());
    process(1020, 1, "ffmpeg");
    assert_eq!(scan_proc_dir(fake_proc.path(), &watched, None), ["ffmpeg"]);
}

#[test]
fn procfs_scanner_matches_short_and_long_process_names_and_ignores_self() {
    let fake_proc = TempDir::new().unwrap();

    // PID 1001: exact comm match
    let p1 = fake_proc.path().join("1001");
    fs::create_dir(&p1).unwrap();
    fs::write(p1.join("comm"), "xfreerdp3\n").unwrap();

    // PID 1002: long name truncated to 15 chars in comm, full basename in cmdline
    let p2 = fake_proc.path().join("1002");
    fs::create_dir(&p2).unwrap();
    fs::write(p2.join("comm"), "very-long-rdp-c\n").unwrap();
    fs::write(
        p2.join("cmdline"),
        b"/usr/bin/very-long-rdp-client\0--fullscreen\0",
    )
    .unwrap();

    // PID 9999: ignored self PID
    let p_self = fake_proc.path().join("9999");
    fs::create_dir(&p_self).unwrap();
    fs::write(p_self.join("comm"), "remmina\n").unwrap();

    let watched = vec![
        "xfreerdp3".into(),
        "very-long-rdp-client".into(),
        "remmina".into(),
    ];
    let matches = scan_proc_dir(fake_proc.path(), &watched, Some(9999));
    assert_eq!(
        matches,
        vec!["very-long-rdp-client".to_string(), "xfreerdp3".to_string()]
    );

    // CachedProcfsScanner: detects launch, exit, and shell exec immediately.
    let mut cached = CachedProcfsScanner::new(fake_proc.path().to_path_buf(), Some(9999));
    assert_eq!(
        cached.running_matches(&watched),
        vec!["very-long-rdp-client".to_string(), "xfreerdp3".to_string()]
    );
    // Remove PID 1001 -> immediately drops on next scan
    fs::remove_dir_all(&p1).unwrap();
    assert_eq!(
        cached.running_matches(&watched),
        vec!["very-long-rdp-client".to_string()]
    );
    // Shell PID 2000 starts as bash, later execs xfreerdp3 -> detected immediately via loadavg delta + young_pids
    fs::write(
        fake_proc.path().join("loadavg"),
        "0.10 0.10 0.10 1/100 1999\n",
    )
    .unwrap();
    let mut delta_scanner = CachedProcfsScanner::new(fake_proc.path().to_path_buf(), Some(9999));
    assert_eq!(
        delta_scanner.running_matches(&watched),
        vec!["very-long-rdp-client".to_string()]
    );
    let p_shell = fake_proc.path().join("2000");
    fs::create_dir(&p_shell).unwrap();
    fs::write(p_shell.join("comm"), "bash\n").unwrap();
    fs::write(
        fake_proc.path().join("loadavg"),
        "0.10 0.10 0.10 1/101 2000\n",
    )
    .unwrap();
    assert_eq!(
        delta_scanner.running_matches(&watched),
        vec!["very-long-rdp-client".to_string()]
    );
    // Same young PID execs xfreerdp3 on next tick -> caught immediately without full /proc scan!
    fs::write(p_shell.join("comm"), "xfreerdp3\n").unwrap();
    assert_eq!(
        delta_scanner.running_matches(&watched),
        vec!["very-long-rdp-client".to_string(), "xfreerdp3".to_string()]
    );
    // Exits -> caught immediately on next tick even with unchanged loadavg!
    fs::remove_dir_all(&p_shell).unwrap();
    assert_eq!(
        delta_scanner.running_matches(&watched),
        vec!["very-long-rdp-client".to_string()]
    );
}

#[test]
fn missing_poster_artwork_never_oscillates_between_mirror_and_poster() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut ctrl = ModeController::new(
        test_config(),
        FakeDisplayBackend::dual_4k_extended(),
        state_path,
        false,
    );
    let t0 = Instant::now();
    ctrl.startup(&mut FakeScanner::new(&[]), t0).unwrap();

    // Switch to Mirror, then simulate background artwork disappearing on disk.
    ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
    ctrl.backend_mut().fail_poster_sync = true;

    // Returning to Auto/Poster must STILL complete RandR restore, update effective_mode=Poster,
    // enable pointer jail, and NOT oscillate when RandR topology change fires immediately after!
    let before = ctrl.backend().randr_mutations;
    ctrl.set_mode(RequestedMode::Auto).unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(ctrl.backend().topology.screen_width, 5760);
    assert!(ctrl.backend().jail_active);
    assert_eq!(ctrl.backend().randr_mutations, before + 1);

    // Subsequent RandR event + trigger ticks must produce 0 extra RandR mutations.
    ctrl.on_topology_changed().unwrap();
    ctrl.poll_triggers(&mut FakeScanner::new(&[]), t0 + Duration::from_secs(5))
        .unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(ctrl.backend().randr_mutations, before + 1);
}

#[test]
fn sleep_and_wake_keep_poster_mode_and_rearm_pointer_jail() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");
    let mut ctrl = ModeController::new(
        test_config(),
        FakeDisplayBackend::dual_4k_extended(),
        state_path,
        false,
    );
    ctrl.startup(&mut FakeScanner::new(&[]), Instant::now())
        .unwrap();

    // Even if user was in ManualMirror before suspending, PrepareForSleep(true) restores Poster!
    ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
    assert!(!ctrl.backend().jail_active);

    let changed = ctrl.on_prepare_for_sleep().unwrap();
    assert!(changed);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert_eq!(ctrl.control_mode(), ControlMode::Auto);
    assert_eq!(ctrl.backend().topology.screen_width, 5760);
    assert!(ctrl.backend().jail_active);

    // On wake (PrepareForSleep(false)), poster stays active and XFixes pointer jail is forcefully re-armed.
    let before_rearms = ctrl.backend().jail_rearm_count;
    ctrl.on_wake_resume(true).unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(ctrl.backend().jail_active);
    assert_eq!(ctrl.backend().jail_rearm_count, before_rearms + 1);
}
