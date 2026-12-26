//! Gerçek X11 (`Xvfb` / `Xephyr`) + oturum D-Bus (`dbus-run-session`) entegrasyon testleri.
//! Çalıştırmak için: `cargo test --test x11_integration -- --ignored --nocapture`
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use image::{Rgba, RgbaImage};
use tempfile::TempDir;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Boş ekran numarasını Xvfb seçer ve sunucu hazır olunca stdout'a yazar.
fn start_xvfb() -> (ChildGuard, String) {
    let mut xvfb = ChildGuard(
        Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1920x1080x24",
                "+extension",
                "RANDR",
                "+extension",
                "XFIXES",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb başlatılamadı"),
    );
    let mut number = String::new();
    BufReader::new(xvfb.0.stdout.take().unwrap())
        .read_line(&mut number)
        .unwrap();
    let number: u32 = number
        .trim()
        .parse()
        .expect("Xvfb hazır olmadan kapandı (boş ekran numarası yok mu?)");
    (xvfb, format!(":{number}"))
}

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_perdeon")
}

#[test]
#[ignore = "Xvfb ve dbus-run-session gerektirir"]
fn wayland_and_missing_display_produce_clear_turkish_error() {
    let dir = TempDir::new().unwrap();
    let bg = dir.path().join("bg.png");
    RgbaImage::from_pixel(64, 64, Rgba([20, 20, 30, 255]))
        .save(&bg)
        .unwrap();
    let cfg = dir.path().join("config.toml");
    fs::write(
        &cfg,
        format!("[poster]\nbackground = \"{}\"\n", bg.display()),
    )
    .unwrap();

    // 1. WAYLAND_DISPLAY set (boş XDG_RUNTIME_DIR: geliştiricinin gerçek oturumuna asla bağlanma)
    let out_wl = Command::new(bin_path())
        .args(["daemon", "--config", cfg.to_str().unwrap()])
        .env("WAYLAND_DISPLAY", "wayland-0")
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("PERDEON_STATE_DIR", dir.path().join("state"))
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert!(!out_wl.status.success());
    let stderr_wl = String::from_utf8_lossy(&out_wl.stderr);
    assert!(
        stderr_wl.contains("Wayland") && stderr_wl.contains("X11"),
        "unexpected stderr: {stderr_wl}"
    );

    // 2. DISPLAY missing
    let out_nodisp = Command::new(bin_path())
        .args(["monitors"])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("XDG_SESSION_TYPE")
        .output()
        .unwrap();
    assert!(!out_nodisp.status.success());
    let stderr_nd = String::from_utf8_lossy(&out_nodisp.stderr);
    assert!(
        stderr_nd.contains("DISPLAY"),
        "unexpected stderr: {stderr_nd}"
    );
}

#[test]
#[ignore = "Xvfb ve dbus-run-session gerektirir"]
fn daemon_runs_on_xvfb_serves_dbus_handles_modes_and_single_instance_lock() {
    let dir = TempDir::new().unwrap();
    let bg = dir.path().join("bg.png");
    RgbaImage::from_pixel(320, 180, Rgba([24, 34, 48, 255]))
        .save(&bg)
        .unwrap();

    let cfg_path = dir.path().join("config.toml");
    fs::write(
        &cfg_path,
        format!(
            "[general]\nprimary = \"auto\"\nposter_outputs = \"auto\"\npointer_jail = true\n\n[poster]\nbackground = \"{}\"\n",
            bg.display()
        ),
    )
    .unwrap();

    let (_xvfb, display) = start_xvfb();

    // dbus-run-session içinde daemon + CLI istemci senaryosunu koştur
    let script = format!(
        r#"
set -euo pipefail
export DISPLAY="{display}"
unset WAYLAND_DISPLAY
unset XDG_SESSION_TYPE
export XDG_STATE_HOME="{state}"
export XDG_RUNTIME_DIR="{runtime}"

"{bin}" monitors

"{bin}" daemon --config "{cfg}" --log-level info &
DPID=$!
trap 'kill -TERM $DPID 2>/dev/null || true; wait $DPID 2>/dev/null || true' EXIT

# Daemon D-Bus'a oturana kadar bekle (en fazla 3 sn)
for i in $(seq 1 30); do
  if "{bin}" status --json >/dev/null 2>&1; then
    break
  fi
  sleep 0.1
done

# Here-strings on purpose: with pipefail, `echo | grep -q` fails when grep exits before echo is done.
STATUS_INIT=$("{bin}" status --json)
echo "INIT: $STATUS_INIT"
grep -Eq '"api_version"[[:space:]]*:[[:space:]]*"1\.0"' <<<"$STATUS_INIT"
grep -Eq '"ok"[[:space:]]*:[[:space:]]*true' <<<"$STATUS_INIT"
grep -Eq '"mode"[[:space:]]*:[[:space:]]*"poster"' <<<"$STATUS_INIT"
grep -Eq '"auto"[[:space:]]*:[[:space:]]*true' <<<"$STATUS_INIT"

# Tek örnek kilidi ikinci daemon'u reddetmeli
if "{bin}" daemon --config "{cfg}" >/dev/null 2>&1; then
  echo "HATA: ikinci daemon örneği engellenmedi!"
  exit 1
fi

"{bin}" mode mirror
STATUS_MIRROR=$("{bin}" status --json)
echo "MIRROR: $STATUS_MIRROR"
grep -Eq '"mode"[[:space:]]*:[[:space:]]*"mirror"' <<<"$STATUS_MIRROR"
grep -Eq '"auto"[[:space:]]*:[[:space:]]*false' <<<"$STATUS_MIRROR"

"{bin}" toggle
STATUS_TOGGLE=$("{bin}" status --json)
echo "TOGGLE: $STATUS_TOGGLE"
grep -Eq '"mode"[[:space:]]*:[[:space:]]*"poster"' <<<"$STATUS_TOGGLE"

"{bin}" mode auto
STATUS_AUTO=$("{bin}" status --json)
echo "AUTO: $STATUS_AUTO"
grep -Eq '"auto"[[:space:]]*:[[:space:]]*true' <<<"$STATUS_AUTO"

# Temiz SIGTERM kapanışı
kill -TERM $DPID
wait $DPID
"#,
        display = display,
        state = dir.path().join("state").display(),
        runtime = dir.path().join("runtime").display(),
        bin = bin_path(),
        cfg = cfg_path.display(),
    );

    fs::create_dir_all(dir.path().join("state")).unwrap();
    fs::create_dir_all(dir.path().join("runtime")).unwrap();

    let output = Command::new("dbus-run-session")
        .args(["--", "bash", "-c", &script])
        .output()
        .expect("dbus-run-session çalıştırılamadı");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "X11+DBus entegrasyon testi başarısız!\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
    );
}

/// A window manager may answer our own events with a layout of its own at any moment.
#[test]
#[ignore = "Xvfb gerektirir"]
fn another_client_cannot_break_a_layout_change() {
    use perdeon::core::types::{LayoutPlan, OutputPlan};
    use perdeon::x11::randr::{apply_layout_with_hook, query_topology};
    use std::sync::mpsc;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::{ConnectionExt as _, Rotation};
    use x11rb::protocol::xproto::ConnectionExt as _;

    let (_xvfb, display) = start_xvfb();
    let (ours, screen) = x11rb::connect(Some(&display)).unwrap();
    let root = ours.setup().roots[screen].root;
    let seen = query_topology(&ours, root).unwrap();
    let output = seen.outputs[0].clone();
    let (area, mode) = (output.geometry.unwrap(), output.current_mode.unwrap());
    let plan = LayoutPlan {
        screen_width: seen.screen_width,
        screen_height: seen.screen_height,
        primary_output_id: output.id,
        outputs: vec![OutputPlan {
            output_id: output.id,
            name: output.name.clone(),
            crtc: output.crtc.unwrap(),
            mode_id: mode.id,
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
            rotation: output.rotation,
            is_primary: true,
        }],
    };

    // The layout changes after it was read: output off, screen smaller than the plan needs.
    let (theirs, _) = x11rb::connect(Some(&display)).unwrap();
    let resources = theirs
        .randr_get_screen_resources_current(root)
        .unwrap()
        .reply()
        .unwrap();
    theirs
        .randr_set_crtc_config(
            output.crtc.unwrap(),
            x11rb::CURRENT_TIME,
            resources.config_timestamp,
            0,
            0,
            0,
            Rotation::ROTATE0,
            &[],
        )
        .unwrap()
        .reply()
        .unwrap();
    theirs
        .randr_set_screen_size(root, 800, 600, 210, 160)
        .unwrap()
        .check()
        .unwrap();

    let (answered, answer) = mpsc::channel();
    let mut other_client = None;
    let changed = apply_layout_with_hook(&ours, root, &plan, || {
        other_client = Some(std::thread::spawn(move || {
            theirs.get_input_focus().unwrap().reply().unwrap();
            answered.send(()).unwrap();
        }));
        assert!(
            answer.recv_timeout(Duration::from_millis(300)).is_err(),
            "another client was served in the middle of the change"
        );
    });
    assert!(changed.unwrap());
    let now = query_topology(&ours, root).unwrap();
    assert_eq!((now.screen_width, now.screen_height), (1920, 1080));
    assert_eq!(now.outputs[0].geometry, Some(area));
    answer.recv_timeout(Duration::from_secs(5)).unwrap();
    other_client.unwrap().join().unwrap();
}

/// The picture is on a disk that is unplugged while the screens are mirrored, and comes back as it
/// was: the windows made in the meantime have to get it.
#[test]
#[ignore = "Xvfb gerektirir"]
fn a_new_window_asks_for_its_picture_until_it_has_one() {
    use perdeon::config::PosterConfig;
    use perdeon::core::backend::DisplayBackend;
    use perdeon::core::types::Rect;
    use perdeon::poster::{compose_poster, ArtworkSignature};
    use perdeon::x11::X11Backend;
    use std::time::Duration;

    let (_xvfb, display) = start_xvfb();
    std::env::set_var("DISPLAY", &display);
    let mut backend = X11Backend::connect(false).unwrap();
    let dir = TempDir::new().unwrap();
    let picture = dir.path().join("poster.png");
    RgbaImage::new(8, 8).save(&picture).unwrap();
    let cfg = PosterConfig {
        background: picture.display().to_string(),
        ..PosterConfig::default()
    };
    let target = [("screen".to_string(), Rect::new(0, 0, 64, 32))];
    let ask = |backend: &mut X11Backend| {
        let jobs = backend.sync_poster_windows_nonblocking(&target, &cfg, false);
        jobs.unwrap().len()
    };

    assert_eq!(ask(&mut backend), 1);
    let drawn = compose_poster(64, 32, &cfg, ArtworkSignature::capture(&cfg)).unwrap();
    backend.apply_composed_poster(drawn).unwrap();
    assert_eq!(ask(&mut backend), 0, "it has its picture");

    backend.close_all_poster_windows();
    assert_eq!(ask(&mut backend), 1);
    // Nothing comes of that one. The next try follows once it cannot be under way any more.
    std::thread::sleep(Duration::from_secs(16));
    assert_eq!(ask(&mut backend), 1, "the window stays without a picture");
}
