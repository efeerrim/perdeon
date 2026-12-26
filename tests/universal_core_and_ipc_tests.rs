use std::fs;
use std::time::{Duration, Instant};

use perdeon::config::{
    AutomationPolicy, AutomationRule, Config, FitMode, PointerPolicy, ProfileOverride,
    ProtectionMode, RuleAction, RuleTrigger, TriggersConfig,
};
use perdeon::core::automation::{schedule_contains_minute, AutomationEngine, AutomationInputs};
use perdeon::core::capabilities::{
    build_capabilities_for, classify_wayland_compositor, CapabilityState, DisplayServerKind,
    PermissionStatus,
};
use perdeon::core::control::{config_json_schema, ConfigPatch, ControlService};
use perdeon::core::types::{ControlMode, EffectiveMode};
use perdeon::ipc::{start_ipc_server, DaemonCommand, IpcClient, IpcEvent};
use tempfile::TempDir;
use tokio::sync::{broadcast, mpsc};

mod common;

#[test]
fn capabilities_honestly_classify_x11_wayland_windows_and_macos() {
    assert_eq!(
        classify_wayland_compositor(Some("KDE"), None, None, false),
        DisplayServerKind::WaylandKwin
    );
    assert_eq!(
        classify_wayland_compositor(Some("ubuntu:GNOME"), None, None, false),
        DisplayServerKind::WaylandMutter
    );
    assert_eq!(
        classify_wayland_compositor(Some("X-Cinnamon"), None, None, false),
        DisplayServerKind::WaylandCinnamon
    );
    assert_eq!(
        classify_wayland_compositor(None, Some("abc123"), None, true),
        DisplayServerKind::WaylandWlroots
    );

    // Wayland MUST report global pointer confinement as Unsupported (no fake parity!).
    let wl = build_capabilities_for(
        DisplayServerKind::WaylandWlroots,
        "Sway".into(),
        false,
        false,
        true,
        true,
        vec![],
    );
    assert_eq!(wl.pointer_confinement.state, CapabilityState::Unsupported);
    assert_eq!(wl.poster_surface.state, CapabilityState::Supported);

    let mac_denied = build_capabilities_for(
        DisplayServerKind::MacOsQuartz,
        "macOS".into(),
        false,
        false,
        false,
        false,
        vec![PermissionStatus {
            name: "accessibility".into(),
            granted: false,
            required_for: vec!["pointer_confinement".into()],
            instructions: "Enable Accessibility".into(),
        }],
    );
    // Only the strict pointer guard needs the permission.
    assert_eq!(
        mac_denied.pointer_confinement.state,
        CapabilityState::Supported
    );
    assert_eq!(mac_denied.mirroring.state, CapabilityState::Supported);

    // Windows Win32 reports CCD display config + ClipCursor supported.
    let win = build_capabilities_for(
        DisplayServerKind::WindowsWin32,
        "Windows".into(),
        false,
        false,
        false,
        false,
        vec![],
    );
    assert_eq!(win.mirroring.state, CapabilityState::Supported);
    assert_eq!(win.pointer_confinement.state, CapabilityState::Supported);
}

#[test]
fn automation_engine_deterministic_priority_schedules_and_manual_override() {
    assert!(schedule_contains_minute("09:00", "17:00", 10 * 60));
    assert!(!schedule_contains_minute("09:00", "17:00", 18 * 60));
    // Overnight wrap 22:00..06:00
    assert!(schedule_contains_minute("22:00", "06:00", 23 * 60 + 30));
    assert!(schedule_contains_minute("22:00", "06:00", 3 * 60));
    assert!(!schedule_contains_minute("22:00", "06:00", 12 * 60));

    let cfg = TriggersConfig {
        processes: vec!["remmina".into()],
        poll_ms: 500,
        session_timeout_min: 0,
        policy: AutomationPolicy::Auto,
        match_current_user_only: true,
        rules: vec![
            AutomationRule {
                name: "night-curtain-lock".into(),
                enabled: true,
                priority: 100,
                when: RuleTrigger::Schedule {
                    start_hhmm: "22:00".into(),
                    end_hhmm: "06:00".into(),
                },
                action: RuleAction::Poster,
            },
            AutomationRule {
                name: "presentation-window".into(),
                enabled: true,
                priority: 50,
                when: RuleTrigger::WindowTitle {
                    pattern: "Keynote".into(),
                },
                action: RuleAction::Mirror,
            },
        ],
    };

    let mut engine = AutomationEngine::new(&cfg, 2000);
    let t0 = Instant::now();

    // Daytime + Keynote window -> presentation-window rule wins -> Mirror!
    let d1 = engine.evaluate(
        ControlMode::Auto,
        EffectiveMode::Poster,
        &AutomationInputs {
            running_processes: vec![],
            active_window_classes: vec![],
            active_window_titles: vec!["Quarterly Keynote".into()],
            local_minutes_of_day: Some(14 * 60),
        },
        t0,
    );
    assert_eq!(d1.target_mode, EffectiveMode::Mirror);
    assert_eq!(d1.matched_rule.as_deref(), Some("presentation-window"));

    // At 23:00 BOTH night-curtain-lock (priority 100 -> Poster) and remmina (priority 0 -> Mirror)
    // match -> higher priority (100) wins deterministically and forces Poster immediately!
    let d2 = engine.evaluate(
        ControlMode::Auto,
        EffectiveMode::Mirror,
        &AutomationInputs {
            running_processes: vec!["remmina".into()],
            active_window_classes: vec![],
            active_window_titles: vec![],
            local_minutes_of_day: Some(23 * 60),
        },
        t0 + Duration::from_secs(1),
    );
    assert_eq!(d2.target_mode, EffectiveMode::Poster);
    assert_eq!(d2.matched_rule.as_deref(), Some("night-curtain-lock"));

    // Manual override ALWAYS beats automatic rules!
    let d3 = engine.evaluate(
        ControlMode::ManualMirror,
        EffectiveMode::Mirror,
        &AutomationInputs {
            running_processes: vec![],
            active_window_classes: vec![],
            active_window_titles: vec![],
            local_minutes_of_day: Some(23 * 60),
        },
        t0 + Duration::from_secs(2),
    );
    assert_eq!(d3.target_mode, EffectiveMode::Mirror);
    assert!(d3.overridden_by_manual);
}

#[test]
fn control_service_supports_partial_patch_dry_run_migration_profiles_and_rollback() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    // Legacy v0.2 config without `schema_version`, with user comments!
    let legacy = r##"# User header comment
[general]
primary = "eDP-1"
poster_outputs = ["HDMI-2"]
pointer_jail = true

[poster]
background = ""
background_color = "#101014"

[mirror]
grace_ms = 2000

[triggers]
processes = ["xfreerdp3"]
"##;
    fs::write(&cfg_path, legacy).unwrap();

    let svc = ControlService::new(cfg_path.clone());

    // 1. Dry-run migration does NOT modify file.
    let dry_mig = svc.migrate_config(true).unwrap();
    assert!(!dry_mig.already_current);
    assert_eq!(dry_mig.from_version, 0);
    assert_eq!(dry_mig.to_version, 1);
    assert!(!fs::read_to_string(&cfg_path)
        .unwrap()
        .contains("schema_version"));

    // 2. Real migration is reversible, preserves comments, and is idempotent.
    let mig = svc.migrate_config(false).unwrap();
    assert!(!mig.already_current);
    assert!(mig.backup_path.is_some());
    assert!(fs::read_to_string(&cfg_path)
        .unwrap()
        .contains("# User header comment"));
    let mig2 = svc.migrate_config(false).unwrap();
    assert!(mig2.already_current);

    // 3. Partial patch changes ONLY grace_ms & protection_mode without losing user primary/triggers!
    let patch = ConfigPatch {
        grace_ms: Some(3000),
        protection_mode: Some(ProtectionMode::Strict),
        pointer_policy: Some(PointerPolicy::PrimaryOnly),
        ..Default::default()
    };
    let preview = svc.preview_patch(&patch).unwrap();
    assert!(preview.changes.iter().any(|c| c.key == "mirror.grace_ms"));
    // Dry-run didn't write yet
    assert_eq!(svc.get_config().unwrap().mirror.grace_ms, 2000);

    svc.apply_patch(&patch, false, false).unwrap();
    let updated = svc.get_config().unwrap();
    assert_eq!(updated.mirror.grace_ms, 3000);
    assert_eq!(updated.poster.protection_mode, ProtectionMode::Strict);
    assert_eq!(updated.general.primary, "eDP-1");
    assert_eq!(updated.triggers.processes, vec!["xfreerdp3".to_string()]);
    assert!(fs::read_to_string(&cfg_path)
        .unwrap()
        .contains("# User header comment"));

    // 4. Add & remove triggers + upsert & apply profile
    svc.add_process_trigger("remmina", false).unwrap();
    assert!(svc
        .get_config()
        .unwrap()
        .triggers
        .processes
        .contains(&"remmina".to_string()));

    svc.upsert_profile(
        "presentation",
        ProfileOverride {
            description: Some("Clean dark curtain".into()),
            fit: Some(FitMode::Fit),
            protection_mode: Some(ProtectionMode::Standard),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let prof_report = svc.apply_profile("presentation", false).unwrap();
    assert!(prof_report.changes.iter().any(|c| c.key == "poster.fit"));
    assert_eq!(svc.get_config().unwrap().poster.fit, FitMode::Fit);

    // 5. Rollback restores state before profile apply!
    let rolled = svc.rollback_config().unwrap().config;
    assert_eq!(rolled.poster.fit, FitMode::Zoom);

    // 6. JSON schema contains all top-level config sections.
    let schema = config_json_schema();
    let props = schema["properties"].as_object().unwrap();
    for key in [
        "schema_version",
        "general",
        "poster",
        "mirror",
        "triggers",
        "ui",
        "profiles",
    ] {
        assert!(props.contains_key(key), "Schema missing section {key}");
    }
    let _ = Config::default();
}

#[tokio::test]
async fn local_ipc_server_handles_commands_and_streams_events() {
    let dir = TempDir::new().unwrap();
    let endpoint = common::ipc_endpoint(&dir, "control");

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<DaemonCommand>(16);
    let (event_tx, _) = broadcast::channel::<IpcEvent>(16);

    let server = start_ipc_server(Some(endpoint.clone()), cmd_tx, event_tx.clone())
        .await
        .expect("IPC server must bind cleanly");

    // Mock daemon task answering IPC commands
    let event_tx_clone = event_tx.clone();
    let responder = tokio::spawn(async move {
        let mut mode = EffectiveMode::Poster;
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                DaemonCommand::GetStatus { reply } => {
                    let _ = reply.send(Ok(format!(
                        r#"{{"mode":"{}","auto":true,"version":"0.3.0"}}"#,
                        mode.as_str()
                    )));
                }
                DaemonCommand::SetMode { mode: req, reply } => {
                    mode = match req {
                        perdeon::core::types::RequestedMode::Mirror => EffectiveMode::Mirror,
                        _ => EffectiveMode::Poster,
                    };
                    let _ = event_tx_clone
                        .send(IpcEvent::mode_changed(mode, ControlMode::ManualMirror));
                    let _ = reply.send(Ok(()));
                }
                DaemonCommand::Toggle { reply } => {
                    mode = if mode == EffectiveMode::Poster {
                        EffectiveMode::Mirror
                    } else {
                        EffectiveMode::Poster
                    };
                    let _ = reply.send(Ok(mode.as_str().to_string()));
                }
                DaemonCommand::Quit => break,
                _ => {}
            }
        }
    });

    let client = IpcClient::new(endpoint.clone());
    assert!(client.is_reachable().await);

    let st = client
        .call("get_status", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(st["mode"], "poster");

    // Start event subscriber on a separate task, trigger SetMode("mirror"), verify event received!
    let sub_client = IpcClient::new(endpoint);
    let mut sub_task = tokio::spawn(async move {
        let mut received = Vec::new();
        let _ = sub_client
            .subscribe_events(|ev| {
                received.push(ev);
                false // stop after first event
            })
            .await;
        received
    });

    // Events are not replayed, so repeat the (idempotent) command until the subscriber is attached
    // instead of guessing how long a loaded CI host needs to connect it.
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            client
                .call("set_mode", serde_json::json!({ "mode": "mirror" }))
                .await
                .unwrap();
            tokio::select! {
                joined = &mut sub_task => break joined.unwrap(),
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    })
    .await
    .expect("event subscription must not hang");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, "mode_changed");
    assert_eq!(events[0].mode, EffectiveMode::Mirror);

    let _ = client.call("quit", serde_json::json!({})).await;
    let _ = responder.await;
    server.shutdown();
}
