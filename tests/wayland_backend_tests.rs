#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::thread;

use perdeon::config::{ProtectionMode, WindowMode};
use perdeon::core::capabilities::{build_capabilities_for, CapabilityState, DisplayServerKind};
use perdeon::core::types::{ROTATION_270_BIT, ROTATION_90_BIT};
use perdeon::platform::wayland::compositors::{
    convert_mutter_state_to_topology, format_sway_output_cmd, hyprland_ipc_request,
    parse_hyprland_monitors_json, parse_kscreen_json, parse_sway_outputs_json,
    sway_ipc_decode_header, sway_ipc_encode, HyprlandRule, MutterDisplayState,
    MutterLogicalMonitor, MutterModeInfo, MutterPhysicalMonitor, SWAY_IPC_GET_OUTPUTS,
};
use perdeon::platform::wayland::protocol::{
    convert_wl_outputs_to_topology, convert_wlr_heads_to_topology, pack_rgba_to_wayland_argb8888,
    select_layer_for_protection, wayland_transform_to_rotation_mask, WlOutputSnapshot,
    WlrHeadSnapshot, WlrModeSnapshot,
};
use tempfile::TempDir;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

#[test]
fn wlr_heads_and_wl_output_convert_correctly_including_rotation() {
    let heads = vec![
        WlrHeadSnapshot {
            id: 1,
            name: "DP-1".into(),
            description: "Primary".into(),
            enabled: true,
            x: 0,
            y: 0,
            transform: 1,
            scale: 1.0,
            mm_width: 527,
            mm_height: 296,
            current_mode_id: Some(10),
            modes: vec![WlrModeSnapshot {
                id: 10,
                width: 1920,
                height: 1080,
                refresh_mhz: 60000,
                preferred: true,
            }],
        },
        WlrHeadSnapshot {
            id: 2,
            name: "HDMI-A-1".into(),
            description: "Portrait Secondary".into(),
            enabled: true,
            x: 1920,
            y: 0,
            transform: wayland_transform_to_rotation_mask(1), // 90 deg
            scale: 1.0,
            mm_width: 800,
            mm_height: 450,
            current_mode_id: Some(20),
            modes: vec![WlrModeSnapshot {
                id: 20,
                width: 3840,
                height: 2160,
                refresh_mhz: 30000,
                preferred: true,
            }],
        },
    ];

    let topo = convert_wlr_heads_to_topology(&heads);
    assert_eq!(topo.outputs.len(), 2);
    assert!(topo.outputs[0].is_primary);
    assert!(!topo.outputs[1].is_primary);
    assert_eq!(topo.outputs[1].rotation, ROTATION_90_BIT);
    // 90 deg rotation swaps 3840x2160 -> 2160x3840
    let g = topo.outputs[1].geometry.unwrap();
    assert_eq!((g.x, g.y, g.width, g.height), (1920, 0, 2160, 3840));
    assert_eq!(topo.screen_width, 1920 + 2160);
    assert_eq!(topo.screen_height, 3840);

    let wl_snaps = vec![WlOutputSnapshot {
        global_name: 5,
        name: "eDP-1".into(),
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
        refresh_mhz: 120000,
        mm_width: 310,
        mm_height: 174,
        transform: wayland_transform_to_rotation_mask(3), // 270 deg
        scale: 2,
    }];
    let wl_topo = convert_wl_outputs_to_topology(&wl_snaps);
    assert_eq!(wl_topo.outputs[0].rotation, ROTATION_270_BIT);
    // 2560x1440 rotated 270 deg = 1440x2560 physical; at scale=2 logical geometry is 720x1280.
    assert_eq!(wl_topo.outputs[0].geometry.unwrap().width, 720);
    assert_eq!(wl_topo.outputs[0].geometry.unwrap().height, 1280);
    assert_eq!(
        wl_topo.outputs[0].current_mode.as_ref().unwrap().width,
        2560
    );
    assert_eq!(
        wl_topo.outputs[0].current_mode.as_ref().unwrap().height,
        1440
    );
}

#[test]
fn hyprland_sway_mutter_and_kscreen_parsers_and_ipc_framing_work() {
    // 1. Hyprland JSON + mock Unix socket IPC roundtrip
    let hypr_json = r#"[
        {
            "id": 0, "name": "DP-1", "width": 1920, "height": 1080, "refreshRate": 60.0,
            "x": 0, "y": 0, "transform": 0, "focused": true, "disabled": false,
            "availableModes": ["1920x1080@60.00Hz", "1280x720@60.00Hz"]
        },
        {
            "id": 1, "name": "HDMI-A-1", "width": 3840, "height": 2160, "refreshRate": 30.0,
            "x": 1920, "y": 0, "transform": 0, "focused": false, "disabled": false,
            "availableModes": ["3840x2160@30.00Hz", "1920x1080@60.00Hz"]
        }
    ]"#;
    let topo = parse_hyprland_monitors_json(hypr_json).unwrap();
    assert_eq!(topo.outputs.len(), 2);
    assert!(topo.outputs[0].is_primary);
    assert_eq!(topo.outputs[1].available_modes.len(), 2);
    let mut rule = HyprlandRule {
        name: "HDMI-A-1".into(),
        enabled: true,
        mode: Some((3840, 2160, 30.0)),
        x: 1920,
        y: 0,
        scale: 1.5,
        transform: 1,
        kept_settings: String::new(),
        mirror: None,
    };
    assert_eq!(
        rule.keyword_request(),
        "keyword monitor HDMI-A-1,3840x2160@30.000,1920x0,1.5,transform,1"
    );
    rule.mirror = Some("DP-1".into());
    assert_eq!(
        rule.keyword_request(),
        "keyword monitor HDMI-A-1,3840x2160@30.000,1920x0,1.5,transform,1,mirror,DP-1"
    );

    let dir = TempDir::new().unwrap();
    let sock_path = dir.path().join("hypr.sock");
    let listener = UnixListener::bind(&sock_path).unwrap();
    let srv = thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut buf = [0u8; 64];
        let n = conn.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"j/monitors all");
        conn.write_all(b"ok").unwrap();
    });
    assert_eq!(
        hyprland_ipc_request(&sock_path, "j/monitors all").unwrap(),
        "ok"
    );
    srv.join().unwrap();

    // 2. Sway IPC binary framing + JSON parser
    let encoded = sway_ipc_encode(SWAY_IPC_GET_OUTPUTS, b"");
    let hdr: [u8; 14] = encoded[..14].try_into().unwrap();
    let (len, ty) = sway_ipc_decode_header(&hdr).unwrap();
    assert_eq!(len, 0);
    assert_eq!(ty, SWAY_IPC_GET_OUTPUTS);

    let sway_json = r#"[
        {
            "id": 1, "name": "eDP-1", "active": true, "primary": true,
            "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080},
            "current_mode": {"width": 1920, "height": 1080, "refresh": 60000},
            "modes": [{"width": 1920, "height": 1080, "refresh": 60000}]
        },
        {
            "id": 2, "name": "HDMI-A-1", "active": true, "primary": false,
            "rect": {"x": 1920, "y": 0, "width": 1920, "height": 1080},
            "current_mode": {"width": 1920, "height": 1080, "refresh": 60000},
            "modes": [{"width": 1920, "height": 1080, "refresh": 60000}]
        }
    ]"#;
    let sway_topo = parse_sway_outputs_json(sway_json).unwrap();
    assert_eq!(sway_topo.outputs.len(), 2);
    assert!(sway_topo.outputs[0].is_primary);
    assert_eq!(
        format_sway_output_cmd("HDMI-A-1", 1920, 1080, 60.0, 1920, 0),
        "output HDMI-A-1 enable pos 1920 0 mode 1920x1080@60.000Hz"
    );

    // 3. GNOME Mutter DisplayConfig conversion
    let mutter = MutterDisplayState {
        serial: 7,
        monitors: vec![
            MutterPhysicalMonitor {
                connector: "DP-1".into(),
                modes: vec![MutterModeInfo {
                    id: "1920x1080@60.000".into(),
                    width: 1920,
                    height: 1080,
                    refresh_hz: 60.0,
                    is_current: true,
                    is_preferred: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            MutterPhysicalMonitor {
                connector: "HDMI-1".into(),
                modes: vec![MutterModeInfo {
                    id: "3840x2160@30.000".into(),
                    width: 3840,
                    height: 2160,
                    refresh_hz: 30.0,
                    is_current: true,
                    is_preferred: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        logical_monitors: vec![
            MutterLogicalMonitor {
                x: 0,
                y: 0,
                scale: 1.0,
                transform: 0,
                primary: true,
                connectors: vec!["DP-1".into()],
            },
            MutterLogicalMonitor {
                x: 1920,
                y: 0,
                scale: 1.0,
                transform: 0,
                primary: false,
                connectors: vec!["HDMI-1".into()],
            },
        ],
        physical_layout: false,
    };
    let mutter_topo = convert_mutter_state_to_topology(&mutter);
    assert_eq!(mutter_topo.outputs.len(), 2);
    assert!(mutter_topo.outputs[0].is_primary);
    assert_eq!(mutter_topo.outputs[1].geometry.unwrap().width, 3840);

    // 4. KDE KScreen JSON parser
    let kscreen_json = r#"{
        "outputs": [
            {
                "id": 1, "name": "DP-1", "connected": true, "enabled": true, "primary": true,
                "rotation": 1, "pos": {"x": 0, "y": 0},
                "currentModeId": "1", "preferredModes": ["1"],
                "modes": [{"id": "1", "refreshRate": 60.0, "size": {"width": 1920, "height": 1080}}]
            },
            {
                "id": 2, "name": "HDMI-A-1", "connected": true, "enabled": true, "primary": false,
                "rotation": 1, "pos": {"x": 1920, "y": 0},
                "currentModeId": "2", "preferredModes": ["2"],
                "modes": [{"id": "2", "refreshRate": 30.0, "size": {"width": 3840, "height": 2160}}]
            }
        ]
    }"#;
    let kde_topo = parse_kscreen_json(kscreen_json).unwrap();
    assert_eq!(kde_topo.outputs.len(), 2);
    assert!(kde_topo.outputs[0].is_primary);
    assert_eq!(kde_topo.outputs[1].geometry.unwrap().x, 1920);
}

#[test]
fn wayland_shm_pixel_packing_layer_selection_and_honest_capabilities() {
    // RGBA [R=0x11, G=0x22, B=0x33, A=0xFF] -> LE ARGB8888 [B=0x33, G=0x22, R=0x11, A=0xFF]
    let packed = pack_rgba_to_wayland_argb8888(&[0x11, 0x22, 0x33, 0xFF]);
    assert_eq!(packed, vec![0x33, 0x22, 0x11, 0xFF]);

    assert_eq!(
        select_layer_for_protection(ProtectionMode::Standard, WindowMode::EwmhBelow),
        Layer::Bottom
    );
    assert_eq!(
        select_layer_for_protection(ProtectionMode::Strict, WindowMode::EwmhBelow),
        Layer::Overlay
    );
    assert_eq!(
        select_layer_for_protection(ProtectionMode::Strict, WindowMode::Override),
        Layer::Overlay
    );

    // Honest capability verification: Wayland never claims global pointer confinement.
    for kind in [
        DisplayServerKind::WaylandWlroots,
        DisplayServerKind::WaylandKwin,
        DisplayServerKind::WaylandMutter,
        DisplayServerKind::WaylandCinnamon,
        DisplayServerKind::WaylandGeneric,
    ] {
        let caps = build_capabilities_for(kind, "test".into(), true, false, true, true, vec![]);
        assert_eq!(
            caps.pointer_confinement.state,
            CapabilityState::Unsupported,
            "Wayland compositor {kind:?} must honestly report pointer_confinement as Unsupported"
        );
    }
}
