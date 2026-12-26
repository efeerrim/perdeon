#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;

use perdeon::config::{PosterConfig, ProtectionMode};
use perdeon::core::capabilities::{
    build_capabilities_with_probe, CapabilityProbe, CapabilityState, DisplayServerKind,
};
use perdeon::core::types::Rect;
use perdeon::platform::wayland::compositors::{
    has_gnome_curtain_extension, GnomeCurtainClient, GNOME_CURTAIN_BUS_NAME,
    GNOME_CURTAIN_OBJECT_PATH,
};
use perdeon::poster::{compose_poster, ArtworkSignature};
use serde_json::Value;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Minimal authentic Wayland wire-protocol server (binary framing over Unix socket)
// ---------------------------------------------------------------------------

fn wl_put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn wl_put_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn wl_put_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len_with_nul = (bytes.len() + 1) as u32;
    wl_put_u32(buf, len_with_nul);
    buf.extend_from_slice(bytes);
    buf.push(0);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn wl_send_msg(stream: &mut UnixStream, obj_id: u32, opcode: u16, payload: &[u8]) {
    let total_len = (8 + payload.len()) as u32;
    let size_op = (total_len << 16) | u32::from(opcode);
    let mut pkt = Vec::with_capacity(total_len as usize);
    wl_put_u32(&mut pkt, obj_id);
    wl_put_u32(&mut pkt, size_op);
    pkt.extend_from_slice(payload);
    let _ = stream.write_all(&pkt);
    let _ = stream.flush();
}

fn wl_send_global(stream: &mut UnixStream, reg_id: u32, name: u32, iface: &str, version: u32) {
    let mut p = Vec::new();
    wl_put_u32(&mut p, name);
    wl_put_str(&mut p, iface);
    wl_put_u32(&mut p, version);
    wl_send_msg(stream, reg_id, 0, &p); // wl_registry::global = opcode 0
}

#[allow(clippy::too_many_arguments)]
fn wl_send_output_events(
    stream: &mut UnixStream,
    out_id: u32,
    name: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    refresh_mhz: i32,
    scale: i32,
) {
    // wl_output::geometry (opcode 0)
    let mut geom = Vec::new();
    wl_put_i32(&mut geom, x);
    wl_put_i32(&mut geom, y);
    wl_put_i32(&mut geom, 527);
    wl_put_i32(&mut geom, 296);
    wl_put_i32(&mut geom, 0); // subpixel
    wl_put_str(&mut geom, "PerdeonTest");
    wl_put_str(&mut geom, name);
    wl_put_i32(&mut geom, 0); // transform = normal
    wl_send_msg(stream, out_id, 0, &geom);

    // wl_output::mode (opcode 1)
    let mut mode = Vec::new();
    wl_put_u32(&mut mode, 0x3); // current | preferred
    wl_put_i32(&mut mode, w);
    wl_put_i32(&mut mode, h);
    wl_put_i32(&mut mode, refresh_mhz);
    wl_send_msg(stream, out_id, 1, &mode);

    // wl_output::scale (opcode 3)
    let mut sc = Vec::new();
    wl_put_i32(&mut sc, scale);
    wl_send_msg(stream, out_id, 3, &sc);

    // wl_output::name (opcode 4, v4)
    let mut nm = Vec::new();
    wl_put_str(&mut nm, name);
    wl_send_msg(stream, out_id, 4, &nm);

    // wl_output::done (opcode 2)
    wl_send_msg(stream, out_id, 2, &[]);
}

fn read_u32_ne(slice: &[u8]) -> u32 {
    u32::from_ne_bytes([slice[0], slice[1], slice[2], slice[3]])
}

fn serve_wayland_client(mut stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut registry_id: Option<u32> = None;
    let mut serial: u32 = 1;

    loop {
        let mut hdr = [0u8; 8];
        if stream.read_exact(&mut hdr).is_err() {
            break;
        }
        let obj_id = read_u32_ne(&hdr[0..4]);
        let size_op = read_u32_ne(&hdr[4..8]);
        let total_len = (size_op >> 16) as usize;
        let opcode = (size_op & 0xFFFF) as u16;
        if !(8..=65_536).contains(&total_len) {
            break;
        }
        let mut payload = vec![0u8; total_len - 8];
        if !payload.is_empty() && stream.read_exact(&mut payload).is_err() {
            break;
        }

        if obj_id == 1 {
            match opcode {
                0 if payload.len() >= 4 => {
                    // wl_display::sync(callback_id)
                    let cb_id = read_u32_ne(&payload[0..4]);
                    let mut done_p = Vec::new();
                    wl_put_u32(&mut done_p, serial);
                    serial += 1;
                    wl_send_msg(&mut stream, cb_id, 0, &done_p); // wl_callback::done
                    let mut del_p = Vec::new();
                    wl_put_u32(&mut del_p, cb_id);
                    wl_send_msg(&mut stream, 1, 1, &del_p); // wl_display::delete_id
                }
                1 if payload.len() >= 4 => {
                    // wl_display::get_registry(registry_id)
                    let reg = read_u32_ne(&payload[0..4]);
                    registry_id = Some(reg);
                    wl_send_global(&mut stream, reg, 1, "wl_compositor", 4);
                    wl_send_global(&mut stream, reg, 2, "wl_shm", 1);
                    wl_send_global(&mut stream, reg, 3, "wl_output", 4);
                    wl_send_global(&mut stream, reg, 4, "wl_output", 4);
                    wl_send_global(&mut stream, reg, 6, "zwlr_layer_shell_v1", 4);
                }
                _ => {}
            }
        } else if Some(obj_id) == registry_id && opcode == 0 && payload.len() >= 12 {
            // wl_registry::bind(name: u32, iface: string, version: u32, new_id: u32)
            let name = read_u32_ne(&payload[0..4]);
            let str_len = read_u32_ne(&payload[4..8]) as usize;
            let padded_str = (str_len + 3) & !3;
            let id_off = 8 + padded_str + 4;
            if payload.len() >= id_off + 4 {
                let new_id = read_u32_ne(&payload[id_off..id_off + 4]);
                match name {
                    3 => wl_send_output_events(
                        &mut stream,
                        new_id,
                        "DP-1",
                        0,
                        0,
                        1920,
                        1080,
                        60_000,
                        1,
                    ),
                    4 => wl_send_output_events(
                        &mut stream,
                        new_id,
                        "HDMI-A-1",
                        1920,
                        0,
                        3840,
                        2160,
                        30_000,
                        1,
                    ),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn real_wayland_wire_socket_drives_perdeon_capabilities_and_display_discovery() {
    let dir = TempDir::new().unwrap();
    let sock_name = "wayland-perdeon-wire-test";
    let sock_path = dir.path().join(sock_name);
    let listener = UnixListener::bind(&sock_path).unwrap();
    listener.set_nonblocking(true).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let srv = thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    thread::spawn(move || serve_wayland_client(stream));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let bin = env!("CARGO_BIN_EXE_perdeon");

    // 1. Verify `perdeon --json capabilities` probes REAL Wayland globals over Unix socket!
    let cap_out = Command::new(bin)
        .args(["--json", "capabilities"])
        .env_remove("DISPLAY")
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
        .env_remove("SWAYSOCK")
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("WAYLAND_DISPLAY", sock_name)
        .env("XDG_CURRENT_DESKTOP", "sway")
        .output()
        .unwrap();
    assert!(
        cap_out.status.success(),
        "capabilities stderr: {}",
        String::from_utf8_lossy(&cap_out.stderr)
    );
    let cap_json: Value = serde_json::from_slice(&cap_out.stdout).unwrap();
    assert_eq!(cap_json["ok"], true);
    assert_eq!(cap_json["data"]["display_server"], "wayland-wlroots");
    assert_eq!(cap_json["data"]["poster_surface"]["state"], "supported");
    assert_eq!(
        cap_json["data"]["poster_surface"]["mechanism"],
        "zwlr-layer-shell-v1"
    );
    assert_eq!(
        cap_json["data"]["pointer_confinement"]["state"],
        "unsupported"
    );

    // 2. Verify `perdeon --json displays` parses REAL wl_output v4 events over the Unix socket!
    let disp_out = Command::new(bin)
        .args(["--json", "displays"])
        .env_remove("DISPLAY")
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
        .env_remove("SWAYSOCK")
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("WAYLAND_DISPLAY", sock_name)
        .env("XDG_CURRENT_DESKTOP", "sway")
        .output()
        .unwrap();
    assert!(
        disp_out.status.success(),
        "displays stderr: {}",
        String::from_utf8_lossy(&disp_out.stderr)
    );
    let disp_json: Value = serde_json::from_slice(&disp_out.stdout).unwrap();
    assert_eq!(disp_json["ok"], true);
    let outputs = disp_json["data"]["outputs"].as_array().unwrap();
    assert_eq!(outputs.len(), 2, "expected 2 wl_outputs: {disp_json}");
    assert_eq!(outputs[0]["name"], "DP-1");
    assert_eq!(outputs[1]["name"], "HDMI-A-1");
    assert_eq!(outputs[1]["geometry"]["width"], 3840);
    assert_eq!(outputs[1]["geometry"]["height"], 2160);

    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
}

// ---------------------------------------------------------------------------
// Optional GNOME Shell Curtain Extension D-Bus Bridge Verification
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct MockCurtainCall {
    connector: String,
    image_path: String,
    strict_above: bool,
}

#[derive(Clone, Default)]
struct MockGnomeCurtain {
    calls: Arc<Mutex<Vec<MockCurtainCall>>>,
    cleared: Arc<Mutex<usize>>,
}

#[zbus::interface(name = "tr.perdeon.GnomeCurtain")]
impl MockGnomeCurtain {
    fn ping(&self) -> String {
        "1.0".to_string()
    }

    #[allow(clippy::too_many_arguments)]
    fn set_curtain(
        &self,
        connector: &str,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
        _color_hex: &str,
        image_path: &str,
        strict_above: bool,
    ) -> bool {
        self.calls.lock().unwrap().push(MockCurtainCall {
            connector: connector.to_string(),
            image_path: image_path.to_string(),
            strict_above,
        });
        true
    }

    fn clear_curtains(&self) -> bool {
        *self.cleared.lock().unwrap() += 1;
        true
    }

    fn active_connectors(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.connector.clone())
            .collect()
    }
}

#[test]
fn gnome_mutter_capability_upgrades_cleanly_when_optional_extension_is_detected() {
    let without_ext = build_capabilities_with_probe(
        DisplayServerKind::WaylandMutter,
        "GNOME".into(),
        &CapabilityProbe {
            has_mutter_dbus: true,
            has_gnome_curtain_ext: false,
            ..Default::default()
        },
        vec![],
    );
    assert_eq!(
        without_ext.poster_surface.state,
        CapabilityState::Unsupported
    );
    assert_eq!(
        without_ext.window_layer_control.state,
        CapabilityState::Unsupported
    );

    let with_ext = build_capabilities_with_probe(
        DisplayServerKind::WaylandMutter,
        "GNOME".into(),
        &CapabilityProbe {
            has_mutter_dbus: true,
            has_gnome_curtain_ext: true,
            ..Default::default()
        },
        vec![],
    );
    assert_eq!(with_ext.poster_surface.state, CapabilityState::Supported);
    assert_eq!(with_ext.poster_surface.mechanism, "gnome-shell-extension");
    assert_eq!(
        with_ext.window_layer_control.state,
        CapabilityState::Supported
    );
    // Global pointer confinement MUST still remain Unsupported on GNOME Wayland!
    assert_eq!(
        with_ext.pointer_confinement.state,
        CapabilityState::Unsupported
    );
}

#[tokio::test]
async fn gnome_curtain_dbus_bridge_roundtrips_over_real_session_dbus() {
    // Only executes the live D-Bus roundtrip if a session D-Bus is reachable (e.g. under
    // `dbus-run-session` or desktop session); otherwise skips gracefully without false pass.
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        return;
    }

    let mock = MockGnomeCurtain::default();
    let calls = Arc::clone(&mock.calls);
    let cleared = Arc::clone(&mock.cleared);

    let _srv_conn = zbus::connection::Builder::session()
        .unwrap()
        .name(GNOME_CURTAIN_BUS_NAME)
        .unwrap()
        .serve_at(GNOME_CURTAIN_OBJECT_PATH, mock)
        .unwrap()
        .build()
        .await
        .unwrap();

    // Run blocking D-Bus client inside spawn_blocking so Tokio stays responsive to serve mock calls!
    let result = tokio::task::spawn_blocking(move || {
        assert!(has_gnome_curtain_extension());
        let mut client = GnomeCurtainClient::connect().unwrap();
        let cfg = PosterConfig {
            protection_mode: ProtectionMode::Strict,
            ..Default::default()
        };
        let sig = ArtworkSignature::capture(&cfg);
        let composed = compose_poster(320, 180, &cfg, sig).unwrap();
        let mut cache = HashMap::new();
        cache.insert((320, 180), composed);

        let targets = vec![("HDMI-1".to_string(), Rect::new(1920, 0, 320, 180))];
        client.sync_targets(&targets, &cfg, &cache).unwrap();
        assert_eq!(client.active_outputs(), vec!["HDMI-1".to_string()]);

        let captured_path = calls.lock().unwrap()[0].image_path.clone();
        assert!(
            std::path::Path::new(&captured_path).is_file(),
            "expected curtain PNG written to {captured_path}"
        );
        assert!(
            calls.lock().unwrap()[0].strict_above,
            "expected strict_above = true"
        );

        client.clear_all();
        assert!(client.active_outputs().is_empty());
        assert!(!std::path::Path::new(&captured_path).exists());
        assert!(*cleared.lock().unwrap() >= 1);
    })
    .await;

    result.unwrap();
}
