#![cfg_attr(target_os = "linux", forbid(unsafe_code))]
#![cfg_attr(not(target_os = "linux"), deny(unsafe_code))]

//! Thin, strictly audited native FFI isolation crate for Perdeon.
//!
//! - On Linux: `#![forbid(unsafe_code)]` (0 unsafe blocks; X11 and Wayland backends live in pure safe Rust).
//! - On Windows & macOS: `#![deny(unsafe_code)]` with minimal `#[allow(unsafe_code)]` wrappers around
//!   official OS APIs (`windows` Win32 CCD/GDI/User32 on Windows; CoreGraphics/AppKit/IOKit on macOS)
//!   so the main `perdeon` crate preserves `#![forbid(unsafe_code)]` unconditionally across all OSes.

use serde::{Deserialize, Serialize};

/// A tool launched to show or update a poster must never start sharing the screen.
pub fn is_perdeon_tool(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.strip_suffix(".exe").unwrap_or(&name),
        "ffmpeg" | "ffplay" | "ffprobe" | "curl" | "xattr"
    )
}

pub fn is_perdeon_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "perdeon" | "perdeon.exe" | "perdeonw.exe"
    )
}

#[cfg(any(test, target_os = "windows", target_os = "macos"))]
#[doc(hidden)]
pub fn external_programs(
    entries: Vec<(u32, u32, String)>,
    marked: impl Fn(u32) -> bool,
) -> Vec<String> {
    let mut own = vec![std::process::id()];
    own.extend(
        entries
            .iter()
            .filter(|(_, _, name)| is_perdeon_process(name))
            .map(|(pid, _, _)| *pid),
    );
    let mut names: Vec<_> = entries
        .into_iter()
        .filter(|(pid, parent, name)| {
            !name.is_empty()
                && !own.contains(pid)
                && !(is_perdeon_tool(name) && (own.contains(parent) || marked(*pid)))
        })
        .map(|(_, _, name)| name)
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn only_our_helpers_are_ignored_by_automation() {
    assert_eq!(
        external_programs(
            vec![
                (700001, 0, "perdeonw.exe".into()),
                (700002, 700001, "ffmpeg.exe".into()),
                (700003, 700001, "curl.exe".into()),
                (700004, 700000, "ffmpeg.exe".into()),
                (700005, 700001, "meeting.exe".into()),
                (700006, std::process::id(), "ffplay".into()),
                (700007, 1, "ffplay".into()),
            ],
            |pid| pid == 700007
        ),
        ["ffmpeg.exe", "meeting.exe"]
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeDisplay {
    pub id: String,
    pub numeric_id: u32,
    pub name: String,
    pub connected: bool,
    pub is_primary: bool,
    pub bounds: NativeRect,
    pub refresh_hz: f64,
    pub scale_factor: f64,
    pub rotation_degrees: u16,
    pub is_mirrored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePermissionInfo {
    pub name: String,
    pub granted: bool,
    pub required_for: Vec<String>,
    pub instructions: String,
}

/// User-triggered actions from the native Windows system tray or macOS menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeTrayAction {
    SetPoster,
    SetMirror,
    SetAuto,
    OpenSettings,
    Quit,
}

/// Live tray/menu-bar presentation state pushed by the daemon to the native UI host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeTrayState {
    pub is_poster: bool,
    pub is_mirror: bool,
    pub is_auto: bool,
    pub turkish: bool,
    pub tooltip: String,
    /// Localized, fixed text only. Never put remote release notes on the desktop.
    pub update: Option<&'static str>,
    pub announce: bool,
}

impl Default for NativeTrayState {
    fn default() -> Self {
        Self {
            is_poster: true,
            is_mirror: false,
            is_auto: true,
            turkish: false,
            tooltip: "Perdeon".to_string(),
            update: None,
            announce: false,
        }
    }
}

/// Localized labels for the native Windows taskbar tray and macOS menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuLabels {
    pub poster: &'static str,
    pub mirror: &'static str,
    pub auto: &'static str,
    pub settings: &'static str,
    pub quit: &'static str,
}

pub const fn tray_menu_labels(turkish: bool) -> TrayMenuLabels {
    if turkish {
        TrayMenuLabels {
            poster: "Poster göster",
            mirror: "Ekranımı paylaş",
            auto: "Otomatik geçiş",
            settings: "Perdeon'u aç",
            quit: "Perdeon'dan çık",
        }
    } else {
        TrayMenuLabels {
            poster: "Show poster",
            mirror: "Share my screen",
            auto: "Switch automatically",
            settings: "Open Perdeon",
            quit: "Quit Perdeon",
        }
    }
}

/// Platform-native power, lock, display topology, and tray events forwarded into the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeSessionEvent {
    GoingToSleep,
    WokeUp,
    ScreenLocked,
    ScreenUnlocked,
    DisplayChanged,
    ShutdownRequested,
    TrayAction(NativeTrayAction),
}

/// Returns the current local wall-clock time as minutes since midnight (`0..1440`).
///
/// - On Unix (Linux & macOS): parses `/etc/localtime` (RFC 8536 TZif v1/v2/v3) in pure safe Rust
///   with zero `unsafe` blocks, falling back to UTC if `/etc/localtime` is absent.
/// - On Windows: queries `GetLocalTime` directly.
pub fn local_minutes_of_day() -> Option<u16> {
    #[cfg(windows)]
    {
        #[allow(unsafe_code)]
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Some(st.wHour.saturating_mul(60).saturating_add(st.wMinute) % 1440)
    }
    #[cfg(unix)]
    {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        let offset_secs = std::fs::read("/etc/localtime")
            .ok()
            .and_then(|bytes| parse_tzif_utc_offset(&bytes, now_secs))
            .unwrap_or(0);
        let local_day_secs = (now_secs + i64::from(offset_secs)).rem_euclid(86_400);
        Some((local_day_secs / 60) as u16)
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// Parses an RFC 8536 TZif (v1/v2/v3) file and returns the UTC offset in seconds at `unix_secs`.
#[cfg(unix)]
pub fn parse_tzif_utc_offset(data: &[u8], unix_secs: i64) -> Option<i32> {
    fn read_be_u32(slice: &[u8], off: usize) -> Option<usize> {
        let bytes: [u8; 4] = slice.get(off..off + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes) as usize)
    }
    fn read_be_i32(slice: &[u8], off: usize) -> Option<i32> {
        let bytes: [u8; 4] = slice.get(off..off + 4)?.try_into().ok()?;
        Some(i32::from_be_bytes(bytes))
    }
    fn read_be_i64(slice: &[u8], off: usize) -> Option<i64> {
        let bytes: [u8; 8] = slice.get(off..off + 8)?.try_into().ok()?;
        Some(i64::from_be_bytes(bytes))
    }

    if data.len() < 44 || &data[0..4] != b"TZif" {
        return None;
    }
    let version = data[4];
    let v1_isutcnt = read_be_u32(data, 20)?;
    let v1_isstdcnt = read_be_u32(data, 24)?;
    let v1_leapcnt = read_be_u32(data, 28)?;
    let v1_timecnt = read_be_u32(data, 32)?;
    let v1_typecnt = read_be_u32(data, 36)?;
    let v1_charcnt = read_be_u32(data, 40)?;

    // Prefer the 64-bit v2/v3 block if present.
    let (block_start, time_size, timecnt, typecnt) = if version == b'2' || version == b'3' {
        let v1_data_len = v1_timecnt
            .checked_mul(4)?
            .checked_add(v1_timecnt)?
            .checked_add(v1_typecnt.checked_mul(6)?)?
            .checked_add(v1_charcnt)?
            .checked_add(v1_leapcnt.checked_mul(8)?)?
            .checked_add(v1_isstdcnt)?
            .checked_add(v1_isutcnt)?;
        let h2 = 44usize.checked_add(v1_data_len)?;
        if data.get(h2..h2 + 4) == Some(b"TZif") && data.len() >= h2 + 44 {
            let tcnt = read_be_u32(data, h2 + 32)?;
            let tycnt = read_be_u32(data, h2 + 36)?;
            (h2 + 44, 8usize, tcnt, tycnt)
        } else {
            (44, 4, v1_timecnt, v1_typecnt)
        }
    } else {
        (44, 4, v1_timecnt, v1_typecnt)
    };

    if typecnt == 0 {
        return None;
    }
    let times_end = block_start.checked_add(timecnt.checked_mul(time_size)?)?;
    let indices_end = times_end.checked_add(timecnt)?;
    let ttinfo_end = indices_end.checked_add(typecnt.checked_mul(6)?)?;
    if ttinfo_end > data.len() {
        return None;
    }

    // Binary search for the last transition <= unix_secs.
    let mut lo = 0usize;
    let mut hi = timecnt;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let off = block_start + mid * time_size;
        let t = if time_size == 8 {
            read_be_i64(data, off)?
        } else {
            i64::from(read_be_i32(data, off)?)
        };
        if t <= unix_secs {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }

    let type_idx = if lo == 0 {
        0usize
    } else {
        usize::from(*data.get(times_end + lo - 1)?)
    };
    if type_idx >= typecnt {
        return None;
    }
    read_be_i32(data, indices_end + type_idx * 6)
}

/// Converts packed RGBA8888 pixels into little-endian BGRA8888 (for Win32 DIB / CoreGraphics).
pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        out.push(px[2]);
        out.push(px[1]);
        out.push(px[0]);
        out.push(px[3]);
    }
    out
}

/// Formats a safely quoted Windows `HKCU\...\Run` command line.
pub fn format_windows_run_command(exe_path: &str, config_path: Option<&str>) -> String {
    let escaped_exe = exe_path.replace('"', "");
    match config_path {
        Some(cfg) if !cfg.trim().is_empty() => {
            let escaped_cfg = cfg.replace('"', "");
            format!("\"{escaped_exe}\" daemon --config \"{escaped_cfg}\"")
        }
        _ => format!("\"{escaped_exe}\" daemon"),
    }
}

/// Maps Windows `DEVMODEW` `dmDisplayOrientation` (0..3) to degrees (0/90/180/270).
pub const fn windows_orientation_to_degrees(dm_orientation: u32) -> u16 {
    match dm_orientation {
        1 => 90,
        2 => 180,
        3 => 270,
        _ => 0,
    }
}

/// Normalizes macOS `CGDisplayRotation` floating-point degrees to canonical 0/90/180/270.
pub fn macos_rotation_to_degrees(deg: f64) -> u16 {
    let norm = ((deg.round() as i32) % 360 + 360) % 360;
    match norm {
        45..=134 => 90,
        135..=224 => 180,
        225..=314 => 270,
        _ => 0,
    }
}

/// Checks whether a point `(x, y)` lies inside any allowed rect; if not, clamps it to the
/// closest point inside the nearest allowed rect (or `fallback` when `allowed` is empty). macOS has
/// places between two pixels: they belong to the pixel on their left, up to the end of the rect.
pub fn clamp_point_to_allowed_rects(
    x: f64,
    y: f64,
    allowed: &[NativeRect],
    fallback: NativeRect,
) -> Option<(f64, f64)> {
    let rects: &[NativeRect] = if allowed.is_empty() {
        std::slice::from_ref(&fallback)
    } else {
        allowed
    };
    for r in rects {
        let (min_x, min_y) = (f64::from(r.x), f64::from(r.y));
        let (end_x, end_y) = (min_x + f64::from(r.width), min_y + f64::from(r.height));
        if (min_x..end_x).contains(&x) && (min_y..end_y).contains(&y) {
            return None;
        }
    }

    let mut best: Option<(f64, (f64, f64))> = None;
    for r in rects {
        let min_x = f64::from(r.x);
        let max_x = min_x + f64::from(r.width.saturating_sub(1));
        let min_y = f64::from(r.y);
        let max_y = min_y + f64::from(r.height.saturating_sub(1));
        let cx = x.clamp(min_x, max_x);
        let cy = y.clamp(min_y, max_y);
        let dx = x - cx;
        let dy = y - cy;
        let dist_sq = dx * dx + dy * dy;
        if best.map_or(true, |(bd, _)| dist_sq < bd) {
            best = Some((dist_sq, (cx, cy)));
        }
    }
    best.map(|(_, pt)| pt)
}

pub mod placement;

#[cfg(target_os = "windows")]
pub mod win32;

#[cfg(target_os = "macos")]
pub mod macos;

/// Returns the compile-time OS identifier handled by this native bridge.
pub const fn target_os_name() -> &'static str {
    std::env::consts::OS
}
