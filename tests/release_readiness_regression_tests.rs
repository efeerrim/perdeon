use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use perdeon::config::{
    AutomationPolicy, AutomationRule, Config, PointerPolicy, PosterConfig, ProfileOverride,
    ProtectionMode, RuleAction, RuleTrigger,
};
use perdeon::core::backend::{DisplayBackend, PendingArtworkJob};
use perdeon::core::capabilities::{
    build_capabilities_with_probe, CapabilityProbe, CapabilityState, DisplayServerKind,
    PermissionStatus,
};
use perdeon::core::control::{ConfigPatch, ControlService, ErrorCode};
use perdeon::core::types::{
    effective_dimensions, ControlMode, EffectiveMode, JailBackendKind, LayoutPlan, ModeInfo,
    OutputInfo, Rect, RequestedMode, ScreenTopology, ROTATION_90_BIT,
};
use perdeon::mcp::{handle_mcp_request_with_session, McpContext, McpSession};
use perdeon::modes::ModeController;
use perdeon::platform::topology_from_native_displays;
use perdeon::poster::{ArtworkSignature, ComposedPoster};
use perdeon::triggers::ProcessScanner;
use perdeon_native::{NativeDisplay, NativeRect};
use serde_json::json;
use tempfile::TempDir;

mod common;

// ---------------------------------------------------------------------------
// 1. Concurrent config writes & comment/profile preservation (Wave 1)
// ---------------------------------------------------------------------------

#[test]
fn concurrent_config_updates_never_lose_profiles_and_preserve_comments() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    // Seed an existing user config with comments and an existing profile.
    fs::write(
        &cfg_path,
        r##"# User top comment must survive concurrent edits
schema_version = 1

[general]
# Keep this inline comment
pointer_jail = true

[poster]
background_color = "#112233"

[profiles.existing]
description = "Pre-existing profile"
"##,
    )
    .unwrap();

    let thread_count = 16;
    let shared_path = Arc::new(cfg_path.clone());
    let mut handles = Vec::with_capacity(thread_count);

    for i in 0..thread_count {
        let p = Arc::clone(&shared_path);
        handles.push(thread::spawn(move || {
            let svc = ControlService::new((*p).clone());
            let name = format!("worker-{i:02}");
            let profile = ProfileOverride {
                description: Some(format!("Concurrent profile {i}")),
                ..Default::default()
            };
            svc.upsert_profile(&name, profile, false)
                .unwrap_or_else(|e| panic!("worker {i} failed: {e}"));
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    let final_cfg = Config::load(&cfg_path).unwrap();
    assert!(final_cfg.profiles.contains_key("existing"));
    assert_eq!(final_cfg.profiles.len(), thread_count + 1);
    for i in 0..thread_count {
        assert!(
            final_cfg.profiles.contains_key(&format!("worker-{i:02}")),
            "lost profile worker-{i:02} during concurrent writes"
        );
    }

    let raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(raw.contains("# User top comment must survive concurrent edits"));
    assert!(raw.contains("# Keep this inline comment"));
}

#[test]
fn profile_override_clear_logo_roundtrips_without_toml_unsupported_none() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");
    let svc = ControlService::new(cfg_path.clone());

    let mut cfg = Config::default();
    cfg.poster.logo = Some("/tmp/original-logo.png".into());
    cfg.save(&cfg_path).unwrap();

    // Save a profile that explicitly clears the logo (logo = None, clear_logo = Some(true)).
    let profile = ProfileOverride {
        description: Some("Clean background without logo".into()),
        logo: None,
        clear_logo: Some(true),
        protection_mode: Some(ProtectionMode::Strict),
        ..Default::default()
    };
    svc.upsert_profile("clean", profile, false).unwrap();

    // Reload from disk and verify TOML roundtrip succeeded cleanly.
    let reloaded = Config::load(&cfg_path).unwrap();
    assert_eq!(reloaded.profiles["clean"].clear_logo, Some(true));
    assert_eq!(reloaded.profiles["clean"].logo, None);

    // Apply profile and confirm active logo is cleared while protection_mode updates.
    svc.apply_profile("clean", false).unwrap();
    let applied = Config::load(&cfg_path).unwrap();
    assert_eq!(applied.poster.logo, None);
    assert_eq!(applied.poster.protection_mode, ProtectionMode::Strict);

    // Remove profile without disturbing active settings.
    svc.remove_profile("clean", false).unwrap();
    let after_remove = Config::load(&cfg_path).unwrap();
    assert!(!after_remove.profiles.contains_key("clean"));
    assert_eq!(after_remove.poster.protection_mode, ProtectionMode::Strict);
}

#[test]
fn config_patch_accepts_canonical_nested_and_flat_json_and_rejects_unknown_fields() {
    // Canonical nested TOML JSON shape (matches `perdeon config get` & JSON Schema).
    let nested = ConfigPatch::from_json_value(&json!({
        "mirror": { "grace_ms": 3500 },
        "poster": { "protection_mode": "strict", "evacuate_windows": true },
        "general": { "pointer_policy": "primary_only" },
        "triggers": { "policy": "confirm", "poll_ms": 750 }
    }))
    .unwrap();
    assert_eq!(nested.grace_ms, Some(3500));
    assert_eq!(nested.protection_mode, Some(ProtectionMode::Strict));
    assert_eq!(nested.evacuate_windows, Some(Some(true)));
    assert_eq!(nested.pointer_policy, Some(PointerPolicy::PrimaryOnly));
    assert_eq!(nested.automation_policy, Some(AutomationPolicy::Confirm));
    assert_eq!(nested.triggers_poll_ms, Some(750));

    // Flat patch shape.
    let flat = ConfigPatch::from_json_value(&json!({
        "grace_ms": 4200,
        "protection_mode": "standard"
    }))
    .unwrap();
    assert_eq!(flat.grace_ms, Some(4200));
    assert_eq!(flat.protection_mode, Some(ProtectionMode::Standard));

    // Unknown top-level field MUST be rejected cleanly with InvalidArguments (never silently dropped).
    let err = ConfigPatch::from_json_value(&json!({ "nonexistent_typo_field": 123 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidArguments);

    // Unknown nested field MUST also be rejected.
    let nested_err =
        ConfigPatch::from_json_value(&json!({ "poster": { "unknown_poster_key": true } }))
            .unwrap_err();
    assert_eq!(nested_err.code, ErrorCode::InvalidArguments);
}

// ---------------------------------------------------------------------------
// 2. Live AutomationEngine, Confirmation, Rollback & Resilience in ModeController
// ---------------------------------------------------------------------------

struct MutableScanner(Vec<String>);

impl ProcessScanner for MutableScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        self.0
            .iter()
            .filter(|p| watched.contains(p))
            .cloned()
            .collect()
    }
}

struct AuditFakeBackend {
    topology: ScreenTopology,
    fail_query_count: usize,
    fail_next_mirror: bool,
    fail_jail_with_permission: bool,
    poster_windows: Vec<(String, Rect)>,
    last_poster_bg: String,
    applied_composed: usize,
    jail_active: bool,
}

impl AuditFakeBackend {
    fn two_monitor() -> Self {
        let fhd = ModeInfo {
            id: 1,
            width: 1920,
            height: 1080,
            refresh_hz: 60.0,
        };
        let uhd = ModeInfo {
            id: 2,
            width: 3840,
            height: 2160,
            refresh_hz: 30.0,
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
                        name: "DP-1".into(),
                        connected: true,
                        is_primary: true,
                        crtc: Some(10),
                        geometry: Some(Rect::new(0, 0, 1920, 1080)),
                        current_mode: Some(fhd.clone()),
                        preferred_mode: Some(fhd.clone()),
                        available_modes: vec![fhd.clone()],
                        available_crtcs: vec![10, 11],
                        rotation: 1,
                        mm_width: 527,
                        mm_height: 296,
                    },
                    OutputInfo {
                        id: 2,
                        name: "HDMI-1".into(),
                        connected: true,
                        is_primary: false,
                        crtc: Some(11),
                        geometry: Some(Rect::new(1920, 0, 3840, 2160)),
                        current_mode: Some(uhd.clone()),
                        preferred_mode: Some(uhd.clone()),
                        available_modes: vec![uhd, fhd],
                        available_crtcs: vec![10, 11],
                        rotation: 1,
                        mm_width: 800,
                        mm_height: 450,
                    },
                ],
            },
            fail_query_count: 0,
            fail_next_mirror: false,
            fail_jail_with_permission: false,
            poster_windows: Vec::new(),
            last_poster_bg: String::new(),
            applied_composed: 0,
            jail_active: false,
        }
    }
}

impl AuditFakeBackend {
    /// Shows `plan`, because the controller reads the layout back instead of trusting the reply.
    fn show(&mut self, plan: &LayoutPlan) -> bool {
        let before = self.topology.clone();
        for planned in &plan.outputs {
            let outputs = &mut self.topology.outputs;
            if let Some(out) = outputs.iter_mut().find(|o| o.id == planned.output_id) {
                let (x, y) = (planned.x, planned.y);
                out.geometry = Some(Rect::new(x, y, planned.width, planned.height));
                let mode = out.available_modes.iter().find(|m| m.id == planned.mode_id);
                out.current_mode = mode.cloned();
            }
        }
        self.topology != before
    }
}

impl DisplayBackend for AuditFakeBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology> {
        if self.fail_query_count > 0 {
            self.fail_query_count -= 1;
            bail!("Transient display server unavailable");
        }
        Ok(self.topology.clone())
    }

    fn apply_layout_for_mirror(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        if self.fail_next_mirror {
            self.fail_next_mirror = false;
            bail!("Simulated mirror failure");
        }
        self.poster_windows.clear();
        Ok(self.show(plan))
    }

    fn apply_layout_for_poster(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        Ok(self.show(plan))
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        _force_redraw: bool,
    ) -> Result<()> {
        self.poster_windows = targets.to_vec();
        self.last_poster_bg = poster_cfg.background.clone();
        Ok(())
    }

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        _force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        self.poster_windows = targets.to_vec();
        self.last_poster_bg = poster_cfg.background.clone();
        let sig = ArtworkSignature::capture(poster_cfg);
        Ok(targets
            .iter()
            .map(|(_, rect)| PendingArtworkJob {
                width: rect.width,
                height: rect.height,
                poster_cfg: poster_cfg.clone(),
                signature: sig.clone(),
            })
            .collect())
    }

    fn apply_composed_poster(&mut self, _composed: ComposedPoster) -> Result<()> {
        self.applied_composed += 1;
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.poster_windows.clear();
    }

    fn enable_pointer_jail(&mut self, _primary: Rect, _screen: (u16, u16)) -> Result<()> {
        if self.fail_jail_with_permission {
            bail!("Accessibility permission required");
        }
        self.jail_active = true;
        Ok(())
    }

    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        _allowed_rects: &[Rect],
        _blocked_rects: &[Rect],
        screen: (u16, u16),
    ) -> Result<()> {
        if policy == PointerPolicy::Disabled {
            self.jail_active = false;
            return Ok(());
        }
        self.enable_pointer_jail(primary, screen)
    }

    fn disable_pointer_jail(&mut self) {
        self.jail_active = false;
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
        self.poster_windows.clear();
        self.jail_active = false;
    }
}

#[test]
fn mode_controller_wires_automation_rules_profile_revert_and_confirm_mirror_auto_return() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");

    let mut cfg = Config::default();
    cfg.poster.background = "/base/poster.png".into();
    cfg.mirror.grace_ms = 200;
    cfg.triggers.processes = vec!["remmina".into()];
    cfg.profiles.insert(
        "present".into(),
        ProfileOverride {
            description: Some("Presentation overlay".into()),
            background: Some("/profile/present.png".into()),
            ..Default::default()
        },
    );
    cfg.triggers.rules = vec![AutomationRule {
        name: "Apply presentation profile when libreoffice runs".into(),
        enabled: true,
        priority: 80,
        when: RuleTrigger::Process {
            name: "soffice.bin".into(),
        },
        action: RuleAction::ApplyProfile {
            profile: "present".into(),
        },
    }];

    let backend = AuditFakeBackend::two_monitor();
    let mut ctrl = ModeController::new(cfg, backend, state_path, false);
    let mut scanner = MutableScanner(vec![]);
    let t0 = Instant::now();
    ctrl.startup(&mut scanner, t0).unwrap();
    assert_eq!(ctrl.backend().last_poster_bg, "/base/poster.png");

    // 1. Structured AutomationRule applies profile dynamically when soffice.bin starts.
    scanner.0 = vec!["soffice.bin".into()];
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_millis(50))
        .unwrap();
    assert_eq!(ctrl.backend().last_poster_bg, "/profile/present.png");

    // 2. When soffice.bin exits, profile cleanly reverts to base config!
    scanner.0.clear();
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_millis(100))
        .unwrap();
    assert_eq!(ctrl.backend().last_poster_bg, "/base/poster.png");

    // 3. AutomationPolicy::Confirm + confirm_mirror keeps ControlMode::Auto so exiting remmina
    //    returns automatically to Poster after grace_ms!
    let mut confirm_cfg = ctrl.config().clone();
    confirm_cfg.triggers.policy = AutomationPolicy::Confirm;
    assert_eq!(ctrl.reload_config(confirm_cfg), None);

    scanner.0 = vec!["remmina".into()];
    let t_confirm = t0 + Duration::from_millis(200);
    ctrl.poll_triggers(&mut scanner, t_confirm).unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(ctrl.status(t_confirm).pending_mirror_confirmation);

    ctrl.confirm_mirror().unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
    assert_eq!(ctrl.control_mode(), ControlMode::Auto);
    assert!(!ctrl.status(t_confirm).pending_mirror_confirmation);

    // Remmina exits -> after grace_ms (200 ms) controller automatically returns to Poster.
    scanner.0.clear();
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_millis(250))
        .unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_millis(500))
        .unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
}

#[test]
fn mode_controller_resilience_rollback_permission_sleep_stale_artwork_and_retry_startup() {
    let dir = TempDir::new().unwrap();
    let state_path = dir.path().join("state.json");

    let mut cfg = Config::default();
    cfg.triggers.processes = vec!["remmina".into()];
    cfg.mirror.grace_ms = 0;

    let mut backend = AuditFakeBackend::two_monitor();
    backend.fail_query_count = 1; // Simulate transient boot failure
    backend.fail_jail_with_permission = true; // Simulate macOS missing Accessibility permission

    let mut ctrl = ModeController::new(cfg, backend, state_path, false);
    let mut scanner = MutableScanner(vec![]);
    let t0 = Instant::now();

    // 1. Initial startup fails transiently, retry_startup_if_needed converges cleanly.
    assert!(ctrl.startup(&mut scanner, t0).is_err());
    assert!(ctrl.retry_startup_if_needed(&mut scanner, t0).unwrap());
    // Poster mode STILL succeeds even when pointer jail fails due to missing OS permission!
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);
    assert!(!ctrl.backend().jail_active);

    // 2. set_mode restores previous control_mode if mirror transition fails.
    ctrl.backend_mut().fail_next_mirror = true;
    assert!(ctrl.set_mode(RequestedMode::Mirror).is_err());
    assert_eq!(ctrl.control_mode(), ControlMode::Auto);
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Poster);

    // 3. Stale composed artwork (wrong signature) is safely discarded.
    let stale_cfg = PosterConfig {
        background: "/stale/old.png".into(),
        ..Default::default()
    };
    let stale_poster =
        ComposedPoster::from_signature_only(3840, 2160, ArtworkSignature::capture(&stale_cfg));
    ctrl.apply_composed_poster(stale_poster).unwrap();
    assert_eq!(ctrl.backend().applied_composed, 0);

    // 4. Sleeping latch suppresses mirror triggers until wake resumes.
    ctrl.on_prepare_for_sleep().unwrap();
    scanner.0 = vec!["remmina".into()];
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_secs(1))
        .unwrap();
    assert_eq!(
        ctrl.effective_mode(),
        EffectiveMode::Poster,
        "must not mirror while system is sleeping"
    );

    ctrl.on_wake_resume(true).unwrap();
    ctrl.poll_triggers(&mut scanner, t0 + Duration::from_secs(2))
        .unwrap();
    assert_eq!(ctrl.effective_mode(), EffectiveMode::Mirror);
}

// ---------------------------------------------------------------------------
// 3. Linux X11 DPI & XFixes Unequal-Height Barrier Regressions (Wave 1)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
#[test]
fn x11_dpi_calculation_and_unequal_height_barrier_seams_have_no_regression() {
    use perdeon::x11::randr::compute_dpi_from_screen_dims;
    use perdeon::x11::xfixes::compute_barriers_for_policy;

    // 3840 px over 1016 mm == 96.0 DPI (not halved!).
    let dpi_96 = compute_dpi_from_screen_dims(3840, 2160, 1016, 571);
    assert!((dpi_96.0 - 96.0).abs() < 0.5, "got {:?}", dpi_96);
    assert!((dpi_96.1 - 96.0).abs() < 0.5, "got {:?}", dpi_96);

    // 0 mm falls back cleanly to (96.0, 96.0).
    assert_eq!(compute_dpi_from_screen_dims(1920, 1080, 0, 0), (96.0, 96.0));

    // 3-monitor+ setup where two poster monitors of UNEQUAL heights sit side-by-side:
    // Allowed: DP-1 (0,0 1920x1080) + DP-2 (1920,0 1920x1080)
    // Blocked: HDMI-1 (3840,0 1920x2160) + HDMI-2 (5760,0 1920x1080)
    // Notice HDMI-1's right edge x=5760 overlaps HDMI-2 for y=0..1080, but y=1080..2160 is EXPOSED!
    // Exact interval subtraction MUST still guard the uncovered span y=1080..2160 on x=5760!
    let dp1 = Rect::new(0, 0, 1920, 1080);
    let dp2 = Rect::new(1920, 0, 1920, 1080);
    let hdmi1 = Rect::new(3840, 0, 1920, 2160);
    let hdmi2 = Rect::new(5760, 0, 1920, 1080);
    let barriers = compute_barriers_for_policy(
        PointerPolicy::BlockPosterOutputs,
        dp1,
        &[dp1, dp2],
        &[hdmi1, hdmi2],
        (7680, 2160),
    );
    let exposed_seam = barriers
        .iter()
        .find(|b| b.x1 == 5760 && b.x2 == 5760 && b.y1 == 1080 && b.y2 == 2160);
    assert!(
        exposed_seam.is_some(),
        "expected uncovered seam barrier at x=5760, y=1080..2160; got {barriers:?}"
    );
}

// ---------------------------------------------------------------------------
// 4. Wayland Protocol Matching, 3-Monitor Mirror Targets & Honest Capabilities
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
#[test]
fn wayland_mode_matching_mirror_target_extraction_and_honest_capabilities() {
    use perdeon::core::layout::{plan_mirror_layout, resolve_roles};
    use perdeon::platform::wayland::compositors::extract_mirror_targets;
    use perdeon::platform::wayland::protocol::{match_wlr_mode_id, WlrModeSnapshot};

    // Cross-connection mode matching by (w, h, refresh_hz).
    let modes = vec![
        WlrModeSnapshot {
            id: 100,
            width: 1920,
            height: 1080,
            refresh_mhz: 59940,
            preferred: false,
        },
        WlrModeSnapshot {
            id: 200,
            width: 3840,
            height: 2160,
            refresh_mhz: 60000,
            preferred: true,
        },
    ];
    assert_eq!(match_wlr_mode_id(&modes, 1920, 1080, 60.0), Some(100));

    // 3-monitor topology: DP-1 (primary), DP-2 (extra working monitor), HDMI-1 (poster).
    // Mirroring HDMI-1 onto DP-1 MUST NOT pull DP-2 into mirror_targets!
    let fhd = ModeInfo {
        id: 1,
        width: 1920,
        height: 1080,
        refresh_hz: 60.0,
    };
    let topo = ScreenTopology {
        screen_width: 5760,
        screen_height: 1080,
        min_width: 320,
        max_width: 16384,
        min_height: 200,
        max_height: 16384,
        outputs: vec![
            OutputInfo {
                id: 1,
                name: "DP-1".into(),
                connected: true,
                is_primary: true,
                crtc: Some(1),
                geometry: Some(Rect::new(0, 0, 1920, 1080)),
                current_mode: Some(fhd.clone()),
                preferred_mode: Some(fhd.clone()),
                available_modes: vec![fhd.clone()],
                available_crtcs: vec![1, 2, 3],
                rotation: 1,
                mm_width: 500,
                mm_height: 280,
            },
            OutputInfo {
                id: 2,
                name: "DP-2".into(),
                connected: true,
                is_primary: false,
                crtc: Some(2),
                geometry: Some(Rect::new(1920, 0, 1920, 1080)),
                current_mode: Some(fhd.clone()),
                preferred_mode: Some(fhd.clone()),
                available_modes: vec![fhd.clone()],
                available_crtcs: vec![1, 2, 3],
                rotation: 1,
                mm_width: 500,
                mm_height: 280,
            },
            OutputInfo {
                id: 3,
                name: "HDMI-1".into(),
                connected: true,
                is_primary: false,
                crtc: Some(3),
                geometry: Some(Rect::new(3840, 0, 1920, 1080)),
                current_mode: Some(fhd.clone()),
                preferred_mode: Some(fhd.clone()),
                available_modes: vec![fhd],
                available_crtcs: vec![1, 2, 3],
                rotation: 1,
                mm_width: 800,
                mm_height: 450,
            },
        ],
    };
    let mut cfg = Config::default();
    cfg.general.primary = "DP-1".into();
    cfg.general.poster_outputs = perdeon::config::PosterOutputsSpec::Outputs(vec!["HDMI-1".into()]);
    let roles = resolve_roles(&topo, &cfg).unwrap();
    let mirror_plan = plan_mirror_layout(&topo, &roles).unwrap();
    let (primary, targets) = extract_mirror_targets(&topo, &mirror_plan);
    assert_eq!(primary, "DP-1");
    assert_eq!(targets, vec!["HDMI-1".to_string()]);
}

#[test]
fn honest_capabilities_never_overclaim_unsupported_or_degraded_features() {
    // GNOME Mutter without layer-shell -> poster_surface MUST be Unsupported, hotplug Degraded.
    let mutter = build_capabilities_with_probe(
        DisplayServerKind::WaylandMutter,
        "GNOME".into(),
        &CapabilityProbe {
            is_xwayland: true,
            has_mutter_dbus: true,
            ..Default::default()
        },
        vec![],
    );
    assert!(mutter.is_xwayland);
    assert_eq!(mutter.poster_surface.state, CapabilityState::Unsupported);
    assert_eq!(
        mutter.pointer_confinement.state,
        CapabilityState::Unsupported
    );
    assert_eq!(mutter.hotplug_events.state, CapabilityState::Degraded);

    // Sway wlroots -> mirroring MUST be Unsupported, poster Supported when layer-shell present.
    let sway = build_capabilities_with_probe(
        DisplayServerKind::WaylandWlroots,
        "sway".into(),
        &CapabilityProbe {
            has_layer_shell: true,
            has_wlr_output_mgmt: true,
            has_sway_ipc: true,
            ..Default::default()
        },
        vec![],
    );
    assert_eq!(sway.mirroring.state, CapabilityState::Unsupported);
    assert_eq!(sway.poster_surface.state, CapabilityState::Supported);

    // Windows -> native Shell_NotifyIconW system tray is now implemented.
    let win = build_capabilities_with_probe(
        DisplayServerKind::WindowsWin32,
        "Windows".into(),
        &CapabilityProbe::default(),
        vec![],
    );
    assert_eq!(win.system_tray.state, CapabilityState::Supported);
    assert_eq!(win.system_tray.mechanism, "win32-shell-notify-icon");

    // macOS without Accessibility -> the pointer is put back without a permission, and native
    // main-thread NSPanel, sleep/wake, screen lock, hotplug, and NSStatusItem are Supported.
    let mac_no_ax = build_capabilities_with_probe(
        DisplayServerKind::MacOsQuartz,
        "macOS".into(),
        &CapabilityProbe::default(),
        vec![PermissionStatus {
            name: "accessibility".into(),
            granted: false,
            required_for: vec!["pointer_confinement".into()],
            instructions: "Grant Accessibility".into(),
        }],
    );
    assert_eq!(mac_no_ax.poster_surface.state, CapabilityState::Supported);
    assert_eq!(
        mac_no_ax.pointer_confinement.state,
        CapabilityState::Supported
    );
    assert_eq!(
        mac_no_ax.pointer_confinement.mechanism,
        "macos-pointer-return"
    );
    assert_eq!(
        mac_no_ax.sleep_wake_events.state,
        CapabilityState::Supported
    );
    assert_eq!(
        mac_no_ax.screen_lock_events.state,
        CapabilityState::Supported
    );
    assert_eq!(mac_no_ax.hotplug_events.state, CapabilityState::Supported);
    assert_eq!(mac_no_ax.system_tray.state, CapabilityState::Supported);
    assert_eq!(mac_no_ax.system_tray.mechanism, "macos-nsstatusitem");

    // macOS WITH Accessibility -> real-time CGEventTap pointer confinement is Supported.
    let mac_with_ax = build_capabilities_with_probe(
        DisplayServerKind::MacOsQuartz,
        "macOS".into(),
        &CapabilityProbe::default(),
        vec![PermissionStatus {
            name: "accessibility".into(),
            granted: true,
            required_for: vec!["pointer_confinement".into()],
            instructions: "Grant Accessibility".into(),
        }],
    );
    assert_eq!(
        mac_with_ax.pointer_confinement.state,
        CapabilityState::Supported
    );
    assert_eq!(
        mac_with_ax.pointer_confinement.mechanism,
        "macos-cgeventtap"
    );

    // Shared localized tray/menu-bar labels (EN/TR) used by Windows Shell_NotifyIconW & macOS NSStatusItem.
    let en = perdeon_native::tray_menu_labels(false);
    let tr = perdeon_native::tray_menu_labels(true);
    assert_eq!(en.poster, "Show poster");
    assert_eq!(tr.poster, "Poster göster");
    assert_eq!(en.quit, "Quit Perdeon");
    assert_eq!(tr.quit, "Perdeon'dan çık");
}

// ---------------------------------------------------------------------------
// 5. Strict MCP JSON-RPC 2.0, Version Negotiation & Parity Tools (Wave 5)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn mcp_session_enforces_jsonrpc2_protocol_negotiation_and_parity_tools() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");
    let ctx = McpContext::new(
        cfg_path.clone(),
        Some(common::ipc_endpoint(&dir, "offline")),
    );
    let mut session = McpSession::new(ctx);

    // 1. Batch array rejected with -32600.
    let batch_err = handle_mcp_request_with_session(json!([]), &mut session)
        .await
        .unwrap();
    assert_eq!(batch_err["error"]["code"], -32600);

    // 2. Wrong/missing jsonrpc field rejected with -32600.
    let bad_ver = handle_mcp_request_with_session(
        json!({ "jsonrpc": "1.0", "id": 1, "method": "ping" }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(bad_ver["error"]["code"], -32600);

    // 3. Negotiate older protocol version "2024-11-05" -> tool replies MUST omit structuredContent.
    let init_old = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(init_old["result"]["protocolVersion"], "2024-11-05");
    assert!(!session.supports_structured_content());

    let cfg_call_old = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "get_config", "arguments": {} }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert!(cfg_call_old["result"].get("structuredContent").is_none());

    // 4. Re-initialize with "2025-06-18" -> non-error tool replies include structuredContent.
    let init_new = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "initialize",
            "params": { "protocolVersion": "2025-06-18" }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(init_new["result"]["protocolVersion"], "2025-06-18");
    assert!(session.supports_structured_content());

    let cfg_call_new = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "get_config", "arguments": {} }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert!(cfg_call_new["result"].get("structuredContent").is_some());

    // 5. Unknown tool & non-object arguments MUST return JSON-RPC -32602.
    let unknown_tool = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "shell_exec", "arguments": {} }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(unknown_tool["error"]["code"], -32602);

    let bad_args = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "get_config", "arguments": "not-an-object" }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(bad_args["error"]["code"], -32602);

    // 6. resources/templates/list, schema mimeType, and offline status error code (-32603).
    let templates = handle_mcp_request_with_session(
        json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/templates/list" }),
        &mut session,
    )
    .await
    .unwrap();
    assert!(templates["result"]["resourceTemplates"].is_array());

    let schema_res = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "resources/read",
            "params": { "uri": "perdeon://config/schema" }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(
        schema_res["result"]["contents"][0]["mimeType"],
        "application/schema+json"
    );

    let offline_status = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "resources/read",
            "params": { "uri": "perdeon://status" }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(offline_status["error"]["code"], -32603);

    // 7. New parity tools: set_profile, remove_profile, set_automation_policy.
    let set_prof = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "set_profile",
                "arguments": { "name": "demo", "description": "Demo profile", "protection_mode": "strict" }
            }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(set_prof["result"]["isError"], false);

    let set_auto = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "set_automation_policy",
                "arguments": { "policy": "confirm", "poll_ms": 600, "grace_ms": 2500 }
            }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(set_auto["result"]["isError"], false);

    let loaded = Config::load(&cfg_path).unwrap();
    assert!(loaded.profiles.contains_key("demo"));
    assert_eq!(loaded.triggers.policy, AutomationPolicy::Confirm);
    assert_eq!(loaded.triggers.poll_ms, 600);
    assert_eq!(loaded.mirror.grace_ms, 2500);

    let rm_prof = handle_mcp_request_with_session(
        json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": { "name": "remove_profile", "arguments": { "name": "demo" } }
        }),
        &mut session,
    )
    .await
    .unwrap();
    assert_eq!(rm_prof["result"]["isError"], false);
    assert!(!Config::load(&cfg_path)
        .unwrap()
        .profiles
        .contains_key("demo"));
}

// ---------------------------------------------------------------------------
// 6. Pure-Rust TZif Local-Time Parser & Native Rotated Topology (Waves 1 & 3)
// ---------------------------------------------------------------------------

#[test]
fn native_local_time_and_rotated_display_topology_avoid_double_rotation() {
    let mins = perdeon_native::local_minutes_of_day().unwrap();
    assert!(mins < 1440, "expected minutes in 0..1440, got {mins}");

    // On Unix, verify /usr/share/zoneinfo/UTC and invalid bytes parse cleanly.
    #[cfg(unix)]
    {
        if Path::new("/usr/share/zoneinfo/UTC").exists() {
            let utc_bytes = fs::read("/usr/share/zoneinfo/UTC").unwrap();
            assert_eq!(
                perdeon_native::parse_tzif_utc_offset(&utc_bytes, 1_700_000_000),
                Some(0)
            );
        }
        assert_eq!(perdeon_native::parse_tzif_utc_offset(b"not-tzif", 0), None);
    }

    // NativeDisplay from Windows/macOS already reports post-rotation portrait bounds (1080x1920)
    // when rotation_degrees = 90. topology_from_native_displays MUST preserve geometry (1080x1920)
    // and un-rotate mode dimensions to physical panel (1920x1080) so effective_dimensions()
    // doesn't double-swap them!
    let native = vec![
        NativeDisplay {
            id: "1".into(),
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
            scale_factor: 1.0,
            rotation_degrees: 0,
            is_mirrored: false,
        },
        NativeDisplay {
            id: "2".into(),
            numeric_id: 2,
            name: "DISPLAY2".into(),
            connected: true,
            is_primary: false,
            bounds: NativeRect {
                x: 1920,
                y: 0,
                width: 1080,
                height: 1920,
            },
            refresh_hz: 60.0,
            scale_factor: 1.0,
            rotation_degrees: 90,
            is_mirrored: false,
        },
    ];

    let topo = topology_from_native_displays(native);
    let portrait = &topo.outputs[1];
    assert_eq!(portrait.rotation, ROTATION_90_BIT);
    assert_eq!(portrait.geometry, Some(Rect::new(1920, 0, 1080, 1920)));
    let mode = portrait.current_mode.as_ref().unwrap();
    assert_eq!((mode.width, mode.height), (1920, 1080));
    assert_eq!(
        effective_dimensions(mode.width, mode.height, portrait.rotation),
        (1080, 1920),
        "effective_dimensions must match post-rotation portrait geometry without double swap"
    );
}

// ---------------------------------------------------------------------------
// 7. Isolated QA State Override & Reusable Agent SKILL.md Hygiene
// ---------------------------------------------------------------------------

#[test]
fn skill_md_frontmatter_and_qa_harnesses_satisfy_release_contract() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Verify skills/perdeon/SKILL.md starts with YAML frontmatter and contains required fields.
    //    Git for Windows may check text files out with CRLF, which is not part of the contract.
    let skill = fs::read_to_string(manifest_dir.join("skills/perdeon/SKILL.md"))
        .unwrap()
        .replace("\r\n", "\n");
    assert!(skill.starts_with("---\n"));
    let end_fm = skill[4..].find("\n---\n").expect("closing frontmatter ---");
    let fm = &skill[4..4 + end_fm];
    assert!(fm.contains("name: perdeon"));
    assert!(fm.contains("license: MIT OR Apache-2.0"));
    assert!(fm.contains("platforms: [linux, macos, windows]"));
    assert!(skill.contains("perdeon --json config get"));
    assert!(skill.contains("preview_config_changes"));

    // 2. Verify optional GNOME Shell extension files exist and match bus contract.
    let ext_dir = manifest_dir.join("contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev");
    let ext_meta: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(ext_dir.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(ext_meta["uuid"], "perdeon-curtain@perdeon.dev");
    let ext_js = fs::read_to_string(ext_dir.join("extension.js")).unwrap();
    assert!(ext_js.contains("tr.perdeon.GnomeCurtain"));
    assert!(ext_js.contains("SetCurtain"));
    assert!(ext_js.contains("ClearCurtains"));

    // 3. Verify both rescue tools offer every action and speak the same file protocol: hardware QA
    //    relies on them to bring the desktop back when Perdeon itself is broken.
    for tool in ["perdeon-rescue.sh", "perdeon-rescue.ps1"] {
        let script = fs::read_to_string(manifest_dir.join("scripts/rescue").join(tool)).unwrap();
        for term in [
            "snapshot",
            "restore",
            "verify",
            "watch",
            "emergency",
            "snapshot.meta",
            "daemon.pid",
            "watch.ready",
            "rescued",
        ] {
            assert!(script.contains(term), "{tool} does not implement {term}");
        }
    }

    // 4. Verify PERDEON_STATE_DIR env isolation in a clean subprocess via `perdeon --json diagnose`.
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("qa-cfg.toml");
    let state_dir = tmp.path().join("isolated-state");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_perdeon"))
        .args(["--json", "--config", cfg.to_str().unwrap(), "diagnose"])
        .env("PERDEON_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], true);
    let reported_state = v["data"]["state_path"].as_str().unwrap();
    assert!(
        reported_state.starts_with(state_dir.to_str().unwrap()),
        "expected state_path inside PERDEON_STATE_DIR, got {reported_state}"
    );
}
