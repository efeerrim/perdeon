//! Windows 10 (build 14393+) & Windows 11 native Win32 safe wrapper layer.
//!
//! Safety & architecture policy:
//! - Runs strictly in the interactive user session (never a Session 0 service, zero admin/UAC,
//!   zero kernel drivers).
//! - Every `unsafe` Win32 FFI call is strictly bounded, documented, and exposes a safe Rust API
//!   so the main `perdeon` crate preserves `#![forbid(unsafe_code)]`.
//! - Minimum supported Windows version: Windows 10 Version 1607 (build 14393) and Windows 11.

// `tests/windows_backend_tests.rs` includes this file as well, so the place is spelled out.
#[path = "win32/apps.rs"]
mod apps;

pub use apps::{programs_with_windows, system_is_turkish};

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{s, w, PCWSTR};
#[cfg(not(test))]
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, SetDisplayConfig,
};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_ROTATION_ROTATE180,
    DISPLAYCONFIG_ROTATION_ROTATE270, DISPLAYCONFIG_ROTATION_ROTATE90,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_ID, QDC_ALL_PATHS, QDC_DATABASE_CURRENT,
    QDC_ONLY_ACTIVE_PATHS, QUERY_DISPLAY_CONFIG_FLAGS, SDC_ALLOW_CHANGES, SDC_APPLY,
    SDC_SAVE_TO_DATABASE, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
    SDC_VALIDATE, SET_DISPLAY_CONFIG_FLAGS,
};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, HWND, LPARAM,
    LRESULT, LUID, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    InvalidateRect, SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DEVMODEW, DIB_RGB_COLORS, ENUM_CURRENT_SETTINGS, HALFTONE, HDC, HMONITOR, MONITORINFOEXW,
    PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_REALTIME, NIF_TIP, NIIF_INFO,
    NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ClipCursor, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    LoadCursorW, LoadIconW, LoadImageW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetProcessDPIAware, SetWindowPos, ShowWindow, TrackPopupMenuEx, TranslateMessage, HICON,
    HWND_BOTTOM, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, IMAGE_ICON, LR_SHARED, MA_NOACTIVATE,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MONITORINFOF_PRIMARY, MSG,
    MWMO_INPUTAVAILABLE, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PM_REMOVE,
    QS_ALLINPUT, SM_CXSMICON, SM_CYSMICON, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_SHOWNOACTIVATE, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOWPOS, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_DISPLAYCHANGE, WM_ENDSESSION, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NULL,
    WM_PAINT, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_QUIT, WM_RBUTTONUP, WM_WINDOWPOSCHANGING,
    WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

use crate::placement::{
    self, layout_differences, mirrors_all_of, same_monitors, stable_display_names,
    DisplayPlacement, MirrorError, MonitorTarget, NameCandidate,
};
use crate::{
    format_windows_run_command, rgba_to_bgra, tray_menu_labels, windows_orientation_to_degrees,
    NativeDisplay, NativePermissionInfo, NativeRect, NativeSessionEvent, NativeTrayAction,
    NativeTrayState,
};

// `tests/windows_backend_tests.rs` includes this file as well. That is why the path is spelled out,
// and some of the helpers are only used there.
#[cfg(test)]
#[path = "win32/fake_ccd.rs"]
#[allow(non_snake_case, unsafe_code, dead_code)]
pub(crate) mod fake_ccd;
#[cfg(test)]
use fake_ccd::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, SetDisplayConfig,
};

const WM_PERDEON_SYNC: u32 = WM_APP + 1;
const WM_PERDEON_CLEAR: u32 = WM_APP + 2;
const WM_PERDEON_SHUTDOWN: u32 = WM_APP + 3;
const WM_PERDEON_TRAY_UPDATE: u32 = WM_APP + 4;
const WM_PERDEON_TRAY_ICON: u32 = WM_APP + 10;

const TRAY_ICON_UID: u32 = 1;
const IDM_TRAY_POSTER: usize = 1001;
const IDM_TRAY_MIRROR: usize = 1002;
const IDM_TRAY_AUTO: usize = 1003;
const IDM_TRAY_SETTINGS: usize = 1004;
const IDM_TRAY_QUIT: usize = 1005;

static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// Enables Per-Monitor V2 DPI awareness (Windows 10 1703+) with runtime dynamic lookup so
/// Windows 10 Version 1607 (build 14393) NEVER crashes at loader time with
/// `STATUS_ENTRYPOINT_NOT_FOUND` on `SetProcessDpiAwarenessContext`.
#[allow(unsafe_code)]
pub fn enable_dpi_awareness() {
    type SetDpiContextFn = unsafe extern "system" fn(isize) -> BOOL;
    type SetDpiAwarenessFn = unsafe extern "system" fn(i32) -> i32;
    const DPI_AWARENESS_CONTEXT_PM_V2: isize = -4;
    const DPI_AWARENESS_CONTEXT_PM_V1: isize = -3;
    const PROCESS_PER_MONITOR_DPI_AWARE: i32 = 2;

    unsafe {
        if let Ok(user32) = GetModuleHandleW(w!("user32.dll")) {
            if let Some(proc) = GetProcAddress(user32, s!("SetProcessDpiAwarenessContext")) {
                let func: SetDpiContextFn = std::mem::transmute(proc);
                if func(DPI_AWARENESS_CONTEXT_PM_V2).as_bool()
                    || func(DPI_AWARENESS_CONTEXT_PM_V1).as_bool()
                {
                    return;
                }
            }
        }
        if let Ok(shcore) = LoadLibraryW(w!("shcore.dll")) {
            if let Some(proc) = GetProcAddress(shcore, s!("SetProcessDpiAwareness")) {
                let func: SetDpiAwarenessFn = std::mem::transmute(proc);
                if func(PROCESS_PER_MONITOR_DPI_AWARE) == 0 {
                    return;
                }
            }
        }
        let _ = SetProcessDPIAware();
    }
}

/// Captured Windows CCD display configuration for atomic rollback and clean shutdown restore.
#[derive(Clone)]
pub struct DisplayConfigSnapshot {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    placements: Vec<DisplayPlacement>,
}

impl DisplayConfigSnapshot {
    pub fn placements(&self) -> &[DisplayPlacement] {
        &self.placements
    }

    pub fn has_mirrored_displays(&self) -> bool {
        placement::has_mirrored_displays(&self.placements)
    }

    fn mirrors_all_displays(&self) -> bool {
        mirrors_all_of(&self.placements, &self.placements)
    }
}

/// Everything needed to put the current layout back after mirroring.
#[derive(Clone)]
pub struct DisplayRestorePoint {
    config: DisplayConfigSnapshot,
    /// Connected monitors at that time, including those that were switched off.
    monitors: Vec<MonitorTarget>,
}

impl DisplayRestorePoint {
    pub fn capture() -> Result<Self, String> {
        let config = capture_display_config()?;
        // An unknown resolution would later pass for an unchanged one.
        if let Some(unread) = config.placements().iter().find(|d| d.width == 0) {
            return Err(format!(
                "Windows did not report the resolution of {}",
                unread.display
            ));
        }
        Ok(Self {
            config,
            monitors: connected_monitors()?,
        })
    }

    pub fn config(&self) -> &DisplayConfigSnapshot {
        &self.config
    }

    pub fn monitors(&self) -> &[MonitorTarget] {
        &self.monitors
    }

    fn switched_off_monitors(&self) -> Vec<&str> {
        let is_on = |m: &MonitorTarget| {
            let mut on = self.config.placements.iter();
            on.any(|p| p.display == m.monitor)
        };
        let off = self.monitors.iter().filter(|m| !is_on(m));
        off.map(|m| m.name.as_str()).collect()
    }

    /// Whether this is what Windows makes of the desktop when it is told to mirror it. Any other
    /// mirrored layout can only be put back with [`restore_mirror`].
    pub fn mirrors_everything(&self) -> bool {
        self.switched_off_monitors().is_empty() && self.config.mirrors_all_displays()
    }

    /// Whether the same monitors are connected as back then. With others the recorded layout would
    /// switch a new one off, or cannot be applied at all.
    pub fn has_same_monitors(&self) -> bool {
        connected_monitors().is_ok_and(|now| same_monitors(&self.monitors, &now))
    }

    /// Asks Windows whether the recorded layout could be applied, without changing anything.
    pub fn rehearse(&self) -> Result<(), String> {
        let (paths, modes) = self.addressed_to(&connected_monitors()?)?;
        let flags = SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG;
        set_display_config(Some((&paths, &modes)), flags)
            .map_err(|code| format!("SetDisplayConfig(validate) failed: WIN32({code})"))
    }

    /// Applies the recorded paths and modes. This form of the call is temporary by definition, so
    /// the layout the user saved in Windows is never overwritten.
    fn apply(&self, monitors_now: &[MonitorTarget]) -> Result<(), String> {
        let (paths, modes) = self.addressed_to(monitors_now)?;
        let flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG;
        // Windows may only adjust the layout if it cannot be applied as recorded.
        set_display_config(Some((&paths, &modes)), flags)
            .or_else(|_| set_display_config(Some((&paths, &modes)), flags | SDC_ALLOW_CHANGES))
            .map_err(|code| format!("SetDisplayConfig(restore) failed: WIN32({code})"))
    }

    /// The recorded paths and modes with the adapter IDs that are valid now.
    fn addressed_to(&self, monitors_now: &[MonitorTarget]) -> Result<PathsAndModes, String> {
        let mut paths = self.config.paths.clone();
        let mut modes = self.config.modes.clone();
        for path in &mut paths {
            let recorded = (luid_key(path.targetInfo.adapterId), path.targetInfo.id);
            let target = placement::current_target(recorded, &self.monitors, monitors_now)
                .ok_or("a display of the recorded layout is no longer connected")?;
            if luid_key(path.sourceInfo.adapterId) == recorded.0 {
                path.sourceInfo.adapterId = key_luid(target.adapter);
            }
            path.targetInfo.adapterId = key_luid(target.adapter);
            path.targetInfo.id = target.target_id;
        }
        for mode in &mut modes {
            // A source belongs to the adapter of the targets it feeds, so any of its paths will do.
            let user = self.config.paths.iter().zip(&paths).find(|(old, _)| {
                let old_id = if mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET {
                    old.targetInfo.id
                } else {
                    old.sourceInfo.id
                };
                old_id == mode.id && luid_key(old.targetInfo.adapterId) == luid_key(mode.adapterId)
            });
            if let Some((_, new)) = user {
                mode.adapterId = new.targetInfo.adapterId;
                if mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET {
                    mode.id = new.targetInfo.id;
                }
            }
        }
        Ok((paths, modes))
    }
}

type PathsAndModes = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

struct RawDisplayConfig {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    topology: DISPLAYCONFIG_TOPOLOGY_ID,
}

/// Reads CCD paths and modes, retrying on `ERROR_INSUFFICIENT_BUFFER` if a display hotplug occurs
/// between size query and read.
#[allow(unsafe_code)]
fn query_display_config(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<RawDisplayConfig, String> {
    for _ in 0..5 {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        let err = unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) };
        if err.0 != 0 {
            return Err(format!(
                "GetDisplayConfigBufferSizes failed: WIN32({})",
                err.0
            ));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let mut topology = DISPLAYCONFIG_TOPOLOGY_ID::default();
        // Windows demands the topology pointer for this one query and rejects it for all others.
        let topology_out = (flags == QDC_DATABASE_CURRENT)
            .then_some(&mut topology as *mut DISPLAYCONFIG_TOPOLOGY_ID);
        let err = unsafe {
            QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                topology_out,
            )
        };
        if err == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if err.0 != 0 {
            return Err(format!("QueryDisplayConfig failed: WIN32({})", err.0));
        }
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        return Ok(RawDisplayConfig {
            paths,
            modes,
            topology,
        });
    }
    Err("QueryDisplayConfig failed: repeated ERROR_INSUFFICIENT_BUFFER".to_string())
}

/// Captures the active Windows DisplayConfig (CCD) paths and modes.
pub fn capture_display_config() -> Result<DisplayConfigSnapshot, String> {
    let raw = query_display_config(QDC_ONLY_ACTIVE_PATHS)?;
    let placements = raw
        .paths
        .iter()
        .map(|path| path_placement(path, &raw.modes))
        .collect();
    Ok(DisplayConfigSnapshot {
        paths: raw.paths,
        modes: raw.modes,
        placements,
    })
}

#[allow(unsafe_code)]
fn path_placement(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> DisplayPlacement {
    let adapter = luid_key(path.sourceInfo.adapterId);
    // SAFETY: paths come from a query without QDC_VIRTUAL_MODE_AWARE, so `modeInfoIdx` is the valid
    // member, and `infoType` tells which member of the mode union is set.
    let source_mode = unsafe {
        modes
            .get(path.sourceInfo.Anonymous.modeInfoIdx as usize)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            .map(|m| m.Anonymous.sourceMode)
            .unwrap_or_default()
    };
    let signal = unsafe {
        modes
            .get(path.targetInfo.Anonymous.modeInfoIdx as usize)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET)
            .map(|m| m.Anonymous.targetMode.targetVideoSignalInfo.activeSize)
            .unwrap_or_default()
    };
    let rate = path.targetInfo.refreshRate;
    let refresh_mhz = (u64::from(rate.Numerator) * 1000)
        .checked_div(u64::from(rate.Denominator))
        .and_then(|mhz| u32::try_from(mhz).ok())
        .unwrap_or(0);
    DisplayPlacement {
        display: target_monitor(path).0,
        source: format!("{adapter:x}:{}", path.sourceInfo.id),
        x: source_mode.position.x,
        y: source_mode.position.y,
        width: source_mode.width,
        height: source_mode.height,
        pixel_width: signal.cx,
        pixel_height: signal.cy,
        refresh_mhz,
        rotation_degrees: match path.targetInfo.rotation {
            DISPLAYCONFIG_ROTATION_ROTATE90 => 90,
            DISPLAYCONFIG_ROTATION_ROTATE180 => 180,
            DISPLAYCONFIG_ROTATION_ROTATE270 => 270,
            _ => 0,
        },
    }
}

/// `DISPLAYCONFIG_TARGET_IN_USE` and the three `DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_*` flags.
const TARGET_IN_USE: u32 = 0x1;
const TARGET_FORCED: u32 = 0x4 | 0x8 | 0x10;

/// Every connected monitor, whether it is part of the desktop or switched off. An output that is
/// forced to be available without a monitor only counts if the desktop uses it.
pub fn connected_monitors() -> Result<Vec<MonitorTarget>, String> {
    let mut monitors: Vec<MonitorTarget> = Vec::new();
    for path in query_display_config(QDC_ALL_PATHS)?.paths {
        let adapter = luid_key(path.targetInfo.adapterId);
        let target_id = path.targetInfo.id;
        let status = path.targetInfo.statusFlags;
        let may_be_empty = status & TARGET_FORCED != 0 && status & TARGET_IN_USE == 0;
        if path.targetInfo.targetAvailable.as_bool()
            && !(may_be_empty && !has_edid(&path))
            && !monitors
                .iter()
                .any(|m| (m.adapter, m.target_id) == (adapter, target_id))
        {
            let (monitor, name) = target_monitor(&path);
            monitors.push(MonitorTarget {
                monitor,
                name,
                adapter,
                target_id,
            });
        }
    }
    Ok(monitors)
}

const fn luid_key(luid: LUID) -> u64 {
    ((luid.HighPart as u32 as u64) << 32) | luid.LowPart as u64
}

const fn key_luid(key: u64) -> LUID {
    LUID {
        LowPart: key as u32,
        HighPart: (key >> 32) as i32,
    }
}

#[allow(unsafe_code)]
fn target_device_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..DISPLAYCONFIG_TARGET_DEVICE_NAME::default()
    };
    (unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } == 0).then_some(name)
}

/// Whether a monitor has identified itself on this path.
#[allow(unsafe_code)]
fn has_edid(path: &DISPLAYCONFIG_PATH_INFO) -> bool {
    const EDID_IDS_VALID: u32 = 0x4;
    // SAFETY: both members of the union are the same 32 bits.
    target_device_name(path)
        .is_some_and(|name| unsafe { name.flags.Anonymous.value } & EDID_IDS_VALID != 0)
}

/// Device path and friendly name of the monitor on this path. Monitors without a device path are
/// told apart by their adapter output, which is stable at least until the driver restarts.
fn target_monitor(path: &DISPLAYCONFIG_PATH_INFO) -> (String, String) {
    let mut device_path = String::new();
    let mut friendly = String::new();
    if let Some(name) = target_device_name(path) {
        device_path = utf16_z_to_string(&name.monitorDevicePath);
        friendly = utf16_z_to_string(&name.monitorFriendlyDeviceName)
            .trim()
            .to_string();
    }
    if device_path.is_empty() {
        let adapter = luid_key(path.targetInfo.adapterId);
        device_path = format!("target:{adapter:x}:{}", path.targetInfo.id);
    }
    if friendly.is_empty() {
        friendly = format!("DISPLAY_TARGET_{}", path.targetInfo.id);
    }
    (device_path, friendly)
}

/// GDI name of an adapter's desktop surface without the `\\.\` prefix, e.g. `DISPLAY2`.
#[allow(unsafe_code)]
fn source_gdi_name(adapter: LUID, source_id: u32) -> Option<String> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: adapter,
            id: source_id,
        },
        ..DISPLAYCONFIG_SOURCE_DEVICE_NAME::default()
    };
    if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
        return None;
    }
    let gdi = utf16_z_to_string(&name.viewGdiDeviceName);
    let short = gdi.trim_start_matches(r"\\.\");
    (!short.is_empty()).then(|| short.to_string())
}

#[allow(unsafe_code)]
fn set_display_config(
    config: Option<(&[DISPLAYCONFIG_PATH_INFO], &[DISPLAYCONFIG_MODE_INFO])>,
    flags: SET_DISPLAY_CONFIG_FLAGS,
) -> Result<(), i32> {
    let (paths, modes) = config.unzip();
    match unsafe { SetDisplayConfig(paths, modes, flags) } {
        0 => Ok(()),
        code => Err(code),
    }
}

/// Polls the layout until it is as wanted, but not for longer than a slow mode switch takes.
fn wait_for_layout(
    wanted: impl Fn(&DisplayConfigSnapshot) -> bool,
) -> Result<DisplayConfigSnapshot, String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let now = capture_display_config()?;
        if wanted(&now) || Instant::now() >= deadline {
            return Ok(now);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Mirrors all displays of `before` and verifies the result. Windows can only do this for every
/// connected display at once, so it is refused if one of them is switched off. If the displays do
/// not show the same picture afterwards, the previous layout is put back.
pub fn enter_clone(before: &DisplayRestorePoint) -> Result<(), MirrorError> {
    let off = before.switched_off_monitors();
    if !off.is_empty() {
        return Err(MirrorError::Refused(format!(
            "UNSUPPORTED_CAPABILITY: Windows can only mirror all connected displays at once, which \
             would also switch on {}. Unplug it, or switch it on in the Windows display settings \
             and use it as a poster output.",
            off.join(", ")
        )));
    }
    set_display_config(None, SDC_VALIDATE | SDC_TOPOLOGY_CLONE).map_err(|code| {
        MirrorError::Refused(format!(
            "Windows reports that these displays cannot mirror each other: WIN32({code})"
        ))
    })?;
    let wanted = before.config.placements();
    let failure = match set_display_config(None, SDC_APPLY | SDC_TOPOLOGY_CLONE) {
        Ok(()) => match wait_for_layout(|now| mirrors_all_of(now.placements(), wanted)) {
            Ok(now) if mirrors_all_of(now.placements(), wanted) => return Ok(()),
            Ok(_) => "Windows did not mirror exactly the displays that are in use".to_string(),
            Err(err) => err,
        },
        Err(code) => format!("SetDisplayConfig(CLONE) failed: WIN32({code})"),
    };
    Err(MirrorError::Failed(match leave_clone(Some(before)) {
        Ok(differences) if differences.is_empty() => failure,
        Ok(differences) => format!(
            "{failure}; the previous layout is not exactly back: {}",
            differences.join("; ")
        ),
        Err(err) => format!("{failure}; restoring the previous layout failed as well: {err}"),
    }))
}

/// Puts back a layout in which the user had mirrored only some of the displays. Returns what still
/// differs from it; an error means that nothing is mirrored.
pub fn restore_mirror(users: &DisplayRestorePoint) -> Result<Vec<String>, String> {
    let monitors_now = connected_monitors()?;
    if !same_monitors(&users.monitors, &monitors_now) {
        return Err("the connected displays have changed since".to_string());
    }
    users.apply(&monitors_now)?;
    let wanted = users.config.placements();
    let now = wait_for_layout(|now| layout_differences(wanted, now.placements()).is_empty())?;
    if !now.has_mirrored_displays() {
        return Err("Windows accepted the layout, but does not mirror the displays".to_string());
    }
    let mut differences = layout_differences(wanted, now.placements());
    differences.extend(replace_remembered_clone(&now, differences.is_empty()));
    Ok(differences)
}

/// Ends the mirror of all displays and puts `before` back. Without it, or if the monitors have
/// changed, Windows' own record of the extended desktop is used, in which the user may have
/// mirrored some of the displays. Returns what still differs from `before`; an error means that
/// displays are still mirrored.
pub fn leave_clone(before: Option<&DisplayRestorePoint>) -> Result<Vec<String>, String> {
    // Windows returns to the topology that was selected last when it restarts or a display is
    // plugged in again. Applying only the recorded layout would leave "clone" selected.
    let mut accepted = set_display_config(None, SDC_APPLY | SDC_TOPOLOGY_EXTEND)
        .map_err(|code| format!("SetDisplayConfig(EXTEND) failed: WIN32({code})"));
    let mut now = wait_for_layout(|now| !now.mirrors_all_displays())?;

    let mut differences = Vec::new();
    if let Some(before) = before {
        let monitors_now = connected_monitors()?;
        if same_monitors(&before.monitors, &monitors_now) {
            let wanted = before.config.placements();
            differences = layout_differences(wanted, now.placements());
            if !differences.is_empty() {
                let applied = before.apply(&monitors_now);
                now = wait_for_layout(|now| {
                    applied.is_err() || layout_differences(wanted, now.placements()).is_empty()
                })?;
                differences = layout_differences(wanted, now.placements());
                match applied {
                    Ok(()) => accepted = Ok(()),
                    Err(err) => differences.push(err),
                }
            }
        } else {
            differences.push("the connected displays have changed since".to_string());
        }
    }
    if now.mirrors_all_displays() || (now.has_mirrored_displays() && accepted.is_err()) {
        return Err(accepted
            .err()
            .unwrap_or_else(|| "Windows still reports mirrored displays".to_string()));
    }
    let exact = before.is_some() && differences.is_empty();
    differences.extend(replace_remembered_clone(&now, exact));
    Ok(differences)
}

/// Saves the layout on the screens if Windows would mirror all displays again after a restart. That
/// outlives Perdeon, so it is only done if the layout is `exact`, the one the user had.
fn replace_remembered_clone(now: &DisplayConfigSnapshot, exact: bool) -> Option<String> {
    if exact && windows_remembers_clone() {
        let saved = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE;
        let _ = set_display_config(Some((&now.paths, &now.modes)), saved);
    }
    windows_remembers_clone()
        .then(|| "Windows may mirror the displays again after a restart".to_string())
}

/// Whether Windows would mirror the connected displays again after a restart or replug.
fn windows_remembers_clone() -> bool {
    query_display_config(QDC_DATABASE_CURRENT)
        .is_ok_and(|saved| saved.topology == DISPLAYCONFIG_TOPOLOGY_CLONE)
}

/// Display names of the last layout without mirroring, by monitor. See [`stable_display_names`].
static EXTENDED_NAMES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Queries connected active displays via `EnumDisplayMonitors`, `GetMonitorInfoW`,
/// `EnumDisplaySettingsW`, `GetDpiForMonitor`, and active CCD clone detection.
///
/// When Windows is in CCD clone (mirror) mode, `EnumDisplayMonitors` collapses cloned outputs into
/// a single `HMONITOR`. To prevent cloned secondary outputs from vanishing from `ScreenTopology`,
/// we inspect `QDC_ONLY_ACTIVE_PATHS` and surface each cloned physical target as a distinct
/// `NativeDisplay` sharing the cloned source bounds!
#[allow(unsafe_code)]
pub fn query_displays() -> Result<Vec<NativeDisplay>, String> {
    enable_dpi_awareness();

    let ccd_snap = capture_display_config().ok();
    let mut collected: Vec<NativeDisplay> = Vec::new();
    let ptr = &mut collected as *mut Vec<NativeDisplay>;

    let ok = unsafe {
        EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(monitor_enum_proc),
            LPARAM(ptr as isize),
        )
    };
    if !ok.as_bool() && collected.is_empty() {
        return Err(format!("EnumDisplayMonitors failed: {:?}", unsafe {
            GetLastError()
        }));
    }

    if let Some(snap) = &ccd_snap {
        let candidates = name_candidates(snap);
        if snap.has_mirrored_displays() {
            add_mirrored_displays(&mut collected, &candidates);
        } else if let Ok(mut names) = EXTENDED_NAMES.lock() {
            *names = candidates
                .into_iter()
                .filter(|c| !c.source_name.is_empty())
                .map(|c| (c.monitor, c.source_name))
                .collect();
        }
    }

    for (idx, d) in collected.iter_mut().enumerate() {
        d.numeric_id = (idx as u32) + 1;
    }

    Ok(collected)
}

fn name_candidates(snap: &DisplayConfigSnapshot) -> Vec<NameCandidate> {
    let layout = &snap.placements;
    let sources: Vec<String> = snap
        .paths
        .iter()
        .map(|p| source_gdi_name(p.sourceInfo.adapterId, p.sourceInfo.id).unwrap_or_default())
        .collect();
    snap.paths
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let (monitor, friendly_name) = target_monitor(path);
            let mirrored = (0..layout.len())
                .any(|other| other != i && layout[i].shows_same_picture(&layout[other]));
            let spare_names = if mirrored {
                (0..16)
                    .map_while(|id| source_gdi_name(path.sourceInfo.adapterId, id))
                    .filter(|name| !sources.contains(name))
                    .collect()
            } else {
                Vec::new()
            };
            NameCandidate {
                monitor,
                mirrored,
                source_name: sources[i].clone(),
                spare_names,
                friendly_name,
            }
        })
        .collect()
}

/// GDI reports a mirrored desktop as one display. Adds the others next to it, so `ModeController`
/// never treats clone mode as a single-monitor setup.
fn add_mirrored_displays(collected: &mut Vec<NativeDisplay>, candidates: &[NameCandidate]) {
    let remembered = EXTENDED_NAMES.lock().map(|n| n.clone()).unwrap_or_default();
    let names = stable_display_names(candidates, &remembered);
    let gdi = collected.clone();
    let mut claimed = vec![false; gdi.len()];
    for (idx, (candidate, name)) in candidates.iter().zip(names).enumerate() {
        let shown = gdi
            .iter()
            .position(|d| d.id.trim_start_matches(r"\\.\") == candidate.source_name)
            .or_else(|| gdi.iter().position(|d| d.is_primary));
        let Some(shown) = shown else { continue };
        if claimed[shown] {
            collected.push(NativeDisplay {
                id: format!("ccd-clone-{}", idx + 1),
                name,
                is_primary: false,
                is_mirrored: true,
                ..gdi[shown].clone()
            });
        } else {
            claimed[shown] = true;
            collected[shown].name = name;
            collected[shown].is_mirrored = candidate.mirrored;
        }
    }
}

#[allow(unsafe_code)]
unsafe extern "system" fn monitor_enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<NativeDisplay>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
        return BOOL(1);
    }

    let dev_name = utf16_z_to_string(&info.szDevice);
    let clean_name = dev_name.trim_start_matches(r"\\.\").to_string();
    let r = info.monitorInfo.rcMonitor;
    let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

    let mut devmode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..DEVMODEW::default()
    };
    let mut refresh_hz = 60.0f64;
    let mut rotation_degrees = 0u16;
    if unsafe {
        EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut devmode,
        )
    }
    .as_bool()
    {
        if devmode.dmDisplayFrequency > 1 {
            refresh_hz = f64::from(devmode.dmDisplayFrequency);
        }
        let orientation = unsafe { devmode.Anonymous1.Anonymous2.dmDisplayOrientation.0 };
        rotation_degrees = windows_orientation_to_degrees(orientation);
    }

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale_factor = (f64::from(dpi_x.max(96)) / 96.0).clamp(0.5, 4.0);

    list.push(NativeDisplay {
        id: dev_name,
        numeric_id: 0,
        name: if clean_name.is_empty() {
            format!("DISPLAY{}", list.len() + 1)
        } else {
            clean_name
        },
        connected: true,
        is_primary,
        bounds: NativeRect {
            x: r.left,
            y: r.top,
            width: (r.right - r.left).max(0) as u32,
            height: (r.bottom - r.top).max(0) as u32,
        },
        refresh_hz,
        scale_factor,
        rotation_degrees,
        is_mirrored: false,
    });

    BOOL(1)
}

/// Confines or releases the mouse pointer using Win32 `ClipCursor`.
#[allow(unsafe_code)]
pub fn clip_cursor(rect: Option<NativeRect>) -> Result<(), String> {
    let win_rect = rect.map(|r| RECT {
        left: r.x,
        top: r.y,
        right: r.x.saturating_add(r.width as i32),
        bottom: r.y.saturating_add(r.height as i32),
    });
    let res = unsafe {
        match &win_rect {
            Some(r) => ClipCursor(Some(r as *const RECT)),
            None => ClipCursor(None),
        }
    };
    res.map_err(|e| format!("ClipCursor failed: {e}"))
}

/// Lists process names running in the **current interactive Windows session** (excluding self PID).
#[allow(unsafe_code)]
pub fn user_processes() -> Vec<(u32, u32, String)> {
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut self_session = 0u32;
    let has_session = unsafe { ProcessIdToSessionId(self_pid, &mut self_session) }.is_ok();

    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };

    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            if pid != 0 && pid != self_pid {
                let mut proc_session = 0u32;
                let same_session = !has_session
                    || (unsafe { ProcessIdToSessionId(pid, &mut proc_session) }.is_ok()
                        && proc_session == self_session);
                if same_session {
                    let name = utf16_z_to_string(&entry.szExeFile);
                    out.push((pid, entry.th32ParentProcessID, name));
                }
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }

    let _ = unsafe { CloseHandle(snap) };
    out
}

/// Installs per-user login autostart in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
/// Requires zero administrator privileges and preserves all user configs/images.
#[allow(unsafe_code)]
pub fn install_user_autostart(exe_path: &str, config_path: Option<&str>) -> Result<(), String> {
    let cmd = format_windows_run_command(exe_path, config_path);
    let mut hkey = HKEY::default();
    let res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if res.is_err() {
        return Err(format!("RegCreateKeyExW(HKCU\\Run) failed: {:?}", res));
    }

    let wide = to_wide_null(&cmd);
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let set_res = unsafe { RegSetValueExW(hkey, w!("Perdeon"), 0, REG_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set_res.is_err() {
        return Err(format!("RegSetValueExW(Perdeon) failed: {:?}", set_res));
    }
    Ok(())
}

/// Removes Perdeon's `HKCU\...\Run` entry without touching `%APPDATA%\Perdeon`.
#[allow(unsafe_code)]
pub fn uninstall_user_autostart() -> Result<(), String> {
    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_res.is_err() {
        return Err(format!("RegOpenKeyExW(Run) failed: {open_res:?}"));
    }
    let deleted = unsafe { RegDeleteValueW(hkey, w!("Perdeon")) };
    let _ = unsafe { RegCloseKey(hkey) };
    if deleted.is_err() && deleted != ERROR_FILE_NOT_FOUND {
        return Err(format!("RegDeleteValueW(Perdeon) failed: {deleted:?}"));
    }
    Ok(())
}

/// Reports Windows permission state (standard user interactive session — zero elevation needed).
pub fn check_permissions() -> Vec<NativePermissionInfo> {
    vec![NativePermissionInfo {
        name: "interactive_user_session".to_string(),
        granted: true,
        required_for: vec![
            "display_layout".to_string(),
            "poster_surface".to_string(),
            "pointer_confinement".to_string(),
            "power_and_session_events".to_string(),
        ],
        instructions:
            "Perdeon runs under normal user privileges inside the interactive desktop session (no Administrator/UAC or Session 0 service required)."
                .to_string(),
    }]
}

// ---------------------------------------------------------------------------
// Native Win32 non-activating poster window host + power/session/hotplug watcher
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct Win32PosterTarget {
    pub output_name: String,
    pub rect: NativeRect,
    pub strict_topmost: bool,
    pub width: u32,
    pub height: u32,
    pub bgra_pixels: Arc<Vec<u8>>,
}

struct HostShared {
    desired: Mutex<Vec<Win32PosterTarget>>,
    active_names: Mutex<Vec<String>>,
    tray_state: Mutex<NativeTrayState>,
    events_tx: Mutex<mpsc::Sender<NativeSessionEvent>>,
}

struct WindowEntry {
    output_name: String,
    hwnd_raw: isize,
    width: u32,
    height: u32,
    bgra: Arc<Vec<u8>>,
    strict_topmost: bool,
}

static HOST_STATE: Mutex<Option<Arc<HostShared>>> = Mutex::new(None);
static WINDOW_MAP: Mutex<Option<HashMap<isize, Arc<WindowEntry>>>> = Mutex::new(None);

/// Owns the dedicated Win32 GUI/message-loop thread for borderless non-activating poster windows
/// and live `WM_POWERBROADCAST` / `WM_WTSSESSION_CHANGE` / `WM_DISPLAYCHANGE` notifications.
pub struct Win32PosterHost {
    control_hwnd: isize,
    shared: Arc<HostShared>,
    events_rx: mpsc::Receiver<NativeSessionEvent>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Win32PosterHost {
    #[allow(unsafe_code)]
    pub fn start() -> Result<Self, String> {
        enable_dpi_awareness();
        let (ev_tx, ev_rx) = mpsc::channel::<NativeSessionEvent>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<isize, String>>();
        let shared = Arc::new(HostShared {
            desired: Mutex::new(Vec::new()),
            active_names: Mutex::new(Vec::new()),
            tray_state: Mutex::new(NativeTrayState::default()),
            events_tx: Mutex::new(ev_tx),
        });
        {
            let mut g = HOST_STATE.lock().unwrap();
            *g = Some(shared.clone());
        }
        {
            let mut wm = WINDOW_MAP.lock().unwrap();
            *wm = Some(HashMap::new());
        }

        let shared_bg = shared.clone();
        let handle = thread::Builder::new()
            .name("perdeon-win32-host".into())
            .spawn(move || unsafe { run_win32_message_loop(shared_bg, ready_tx) })
            .map_err(|e| format!("Failed to spawn Win32 host thread: {e}"))?;

        let control_hwnd = ready_rx
            .recv()
            .map_err(|e| format!("Win32 host startup failed: {e}"))??;

        Ok(Self {
            control_hwnd,
            shared,
            events_rx: ev_rx,
            thread: Some(handle),
        })
    }

    #[allow(unsafe_code)]
    pub fn sync_targets(&self, targets: Vec<Win32PosterTarget>) -> Result<(), String> {
        // GDI receives a raw pointer. Never ask it to read beyond the supplied slice.
        if targets.iter().any(|t| {
            t.width == 0
                || t.height == 0
                || (t.width as usize)
                    .checked_mul(t.height as usize)
                    .and_then(|n| n.checked_mul(4))
                    != Some(t.bgra_pixels.len())
        }) {
            return Err("Invalid poster pixels".into());
        }
        *self
            .shared
            .desired
            .lock()
            .map_err(|_| "Poster host unavailable")? = targets;
        unsafe {
            PostMessageW(
                HWND(self.control_hwnd as *mut _),
                WM_PERDEON_SYNC,
                WPARAM(0),
                LPARAM(0),
            )
            .map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    #[allow(unsafe_code)]
    pub fn clear_all(&self) {
        if let Ok(mut guard) = self.shared.desired.lock() {
            guard.clear();
        }
        unsafe {
            let _ = PostMessageW(
                HWND(self.control_hwnd as *mut _),
                WM_PERDEON_CLEAR,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    #[allow(unsafe_code)]
    pub fn update_tray(&self, mut state: NativeTrayState) {
        let announce = std::mem::take(&mut state.announce);
        if let Ok(mut guard) = self.shared.tray_state.lock() {
            *guard = state;
        }
        unsafe {
            let _ = PostMessageW(
                HWND(self.control_hwnd as *mut _),
                WM_PERDEON_TRAY_UPDATE,
                WPARAM(usize::from(announce)),
                LPARAM(0),
            );
        }
    }

    pub fn active_outputs(&self) -> Vec<String> {
        self.shared
            .active_names
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn drain_events(&self) -> Vec<NativeSessionEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn convert_rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
        rgba_to_bgra(rgba)
    }
}

impl Drop for Win32PosterHost {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        let _ = clip_cursor(None);
        unsafe {
            let _ = PostMessageW(
                HWND(self.control_hwnd as *mut _),
                WM_PERDEON_SHUTDOWN,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

#[allow(unsafe_code)]
unsafe fn run_win32_message_loop(
    shared: Arc<HostShared>,
    ready_tx: mpsc::Sender<Result<isize, String>>,
) {
    let hinstance = match GetModuleHandleW(None) {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
            return;
        }
    };

    let ctrl_class = w!("PerdeonControlHostClass");
    let poster_class = w!("PerdeonPosterSurfaceClass");

    let arrow_cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
    let wc_ctrl = WNDCLASSW {
        lpfnWndProc: Some(control_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: arrow_cursor,
        lpszClassName: ctrl_class,
        ..WNDCLASSW::default()
    };
    let wc_poster = WNDCLASSW {
        lpfnWndProc: Some(poster_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: arrow_cursor,
        lpszClassName: poster_class,
        ..WNDCLASSW::default()
    };
    RegisterClassW(&wc_ctrl);
    RegisterClassW(&wc_poster);

    // Hidden top-level window (NOT HWND_MESSAGE) so WM_POWERBROADCAST, WM_DISPLAYCHANGE,
    // WM_QUERYENDSESSION, and WTSRegisterSessionNotification events are reliably delivered.
    let ctrl_hwnd = match CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        ctrl_class,
        w!("Perdeon Control Host"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        hinstance,
        None,
    ) {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("CreateWindowExW(control) failed: {e}")));
            return;
        }
    };

    let _ = WTSRegisterSessionNotification(ctrl_hwnd, NOTIFY_FOR_THIS_SESSION);
    WM_TASKBAR_CREATED.store(
        RegisterWindowMessageW(w!("TaskbarCreated")),
        Ordering::Relaxed,
    );
    let initial_tray = shared
        .tray_state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    add_or_update_tray_icon(ctrl_hwnd, &initial_tray, false);
    let _ = ready_tx.send(Ok(ctrl_hwnd.0 as isize));

    let mut msg = MSG::default();
    // Strictly check `> 0` so a `-1` Win32 error never turns into an infinite busy loop!
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    remove_tray_icon(ctrl_hwnd);
    destroy_all_poster_hwnds(&shared);
    let _ = WTSUnRegisterSessionNotification(ctrl_hwnd);
    let _ = DestroyWindow(ctrl_hwnd);
}

/// The icon inside the program file, in the size of the notification area. Programs without one, such
/// as the tests, get the icon Windows has for them.
#[allow(unsafe_code)]
unsafe fn tray_icon() -> HICON {
    // `build.rs` of the main crate gives the icon this number.
    let own = PCWSTR(1 as *const u16);
    GetModuleHandleW(None)
        .and_then(|program| {
            LoadImageW(
                program,
                own,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            )
        })
        .map(|icon| HICON(icon.0))
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
        .unwrap_or_default()
}

#[allow(unsafe_code)]
unsafe fn build_tray_nid(hwnd: HWND, tooltip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_PERDEON_TRAY_ICON,
        hIcon: tray_icon(),
        ..NOTIFYICONDATAW::default()
    };
    let wide: Vec<u16> = tooltip.encode_utf16().take(nid.szTip.len() - 1).collect();
    for (dst, src) in nid.szTip.iter_mut().zip(wide.iter()) {
        *dst = *src;
    }
    nid
}

#[allow(unsafe_code)]
unsafe fn add_or_update_tray_icon(hwnd: HWND, state: &NativeTrayState, modify: bool) {
    let mut nid = build_tray_nid(hwnd, &state.tooltip);
    if let Some(label) = state.update.filter(|_| state.announce && !state.is_mirror) {
        nid.uFlags |= NIF_INFO | NIF_REALTIME;
        nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        for (dst, src) in nid.szInfoTitle.iter_mut().zip("Perdeon".encode_utf16()) {
            *dst = src;
        }
        for (dst, src) in nid.szInfo.iter_mut().zip(label.encode_utf16().take(255)) {
            *dst = src;
        }
    }
    if modify {
        if !Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    } else {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

#[allow(unsafe_code)]
unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        ..NOTIFYICONDATAW::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

#[allow(unsafe_code)]
unsafe fn show_tray_context_menu(hwnd: HWND) {
    let state = HOST_STATE
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|s| s.tray_state.lock().ok().map(|t| t.clone()))
        .unwrap_or_default();
    let labels = tray_menu_labels(state.turkish);

    let Ok(hmenu) = CreatePopupMenu() else {
        return;
    };

    let poster_w = to_wide_null(labels.poster);
    let mirror_w = to_wide_null(labels.mirror);
    let auto_w = to_wide_null(labels.auto);
    let settings_w = to_wide_null(labels.settings);
    let quit_w = to_wide_null(labels.quit);

    let check = |active: bool| {
        if active {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        }
    };

    let _ = AppendMenuW(
        hmenu,
        check(state.is_poster && !state.is_auto),
        IDM_TRAY_POSTER,
        PCWSTR(poster_w.as_ptr()),
    );
    let _ = AppendMenuW(
        hmenu,
        check(state.is_mirror && !state.is_auto),
        IDM_TRAY_MIRROR,
        PCWSTR(mirror_w.as_ptr()),
    );
    let _ = AppendMenuW(
        hmenu,
        check(state.is_auto),
        IDM_TRAY_AUTO,
        PCWSTR(auto_w.as_ptr()),
    );
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        hmenu,
        MF_STRING,
        IDM_TRAY_SETTINGS,
        PCWSTR(settings_w.as_ptr()),
    );
    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(hmenu, MF_STRING, IDM_TRAY_QUIT, PCWSTR(quit_w.as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    // Required by Win32 Shell_NotifyIconW contract so clicking outside cleanly closes the menu.
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenuEx(
        hmenu,
        (TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
        pt.x,
        pt.y,
        hwnd,
        None,
    )
    .0 as usize;
    let _ = DestroyMenu(hmenu);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));

    let action = match cmd {
        IDM_TRAY_POSTER => Some(NativeTrayAction::SetPoster),
        IDM_TRAY_MIRROR => Some(NativeTrayAction::SetMirror),
        IDM_TRAY_AUTO => Some(NativeTrayAction::SetAuto),
        IDM_TRAY_SETTINGS => Some(NativeTrayAction::OpenSettings),
        IDM_TRAY_QUIT => Some(NativeTrayAction::Quit),
        _ => None,
    };
    if let Some(act) = action {
        emit_session_event(NativeSessionEvent::TrayAction(act));
    }
}

#[allow(unsafe_code)]
unsafe fn destroy_all_poster_hwnds(shared: &Arc<HostShared>) {
    // Always release WINDOW_MAP mutex BEFORE calling DestroyWindow (which dispatches WM_DESTROY
    // synchronously on this thread — holding WINDOW_MAP across it would risk re-entrant deadlock!).
    let hwnds: Vec<isize> = if let Ok(mut guard) = WINDOW_MAP.lock() {
        guard
            .as_mut()
            .map(|map| map.drain().map(|(h, _)| h).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for h in hwnds {
        let _ = DestroyWindow(HWND(h as *mut _));
    }
    if let Ok(mut names) = shared.active_names.lock() {
        names.clear();
    }
}

#[allow(unsafe_code)]
unsafe fn apply_desired_poster_windows(shared: &Arc<HostShared>) {
    let targets = shared.desired.lock().map(|g| g.clone()).unwrap_or_default();

    if targets.is_empty() {
        destroy_all_poster_hwnds(shared);
        return;
    }

    let Ok(hinstance) = GetModuleHandleW(None) else {
        return;
    };

    // Snapshot existing windows by output_name so we can update in-place without destroying and
    // flashing HWNDs! Destroy only stale outputs.
    let existing: Vec<Arc<WindowEntry>> = if let Ok(guard) = WINDOW_MAP.lock() {
        guard
            .as_ref()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut to_destroy: Vec<isize> = Vec::new();
    let mut reusable: HashMap<String, Arc<WindowEntry>> = HashMap::new();
    for entry in existing {
        // SetWindowPos changes the level in place, keeping the old opaque surface alive.
        let still_matching = targets.iter().find(|t| t.output_name == entry.output_name);
        if still_matching.is_some() {
            reusable.insert(entry.output_name.clone(), entry);
        } else {
            to_destroy.push(entry.hwnd_raw);
        }
    }

    if !to_destroy.is_empty() {
        if let Ok(mut guard) = WINDOW_MAP.lock() {
            if let Some(map) = guard.as_mut() {
                for h in &to_destroy {
                    map.remove(h);
                }
            }
        }
        for h in to_destroy {
            let _ = DestroyWindow(HWND(h as *mut _));
        }
    }

    let mut active_names = Vec::with_capacity(targets.len());
    for t in targets {
        let bgra_arc = t.bgra_pixels;
        if let Some(prev) = reusable.remove(&t.output_name) {
            let hwnd = HWND(prev.hwnd_raw as *mut _);
            let updated = Arc::new(WindowEntry {
                output_name: t.output_name.clone(),
                hwnd_raw: prev.hwnd_raw,
                width: t.width,
                height: t.height,
                bgra: bgra_arc,
                strict_topmost: t.strict_topmost,
            });
            if let Ok(mut guard) = WINDOW_MAP.lock() {
                if let Some(map) = guard.as_mut() {
                    map.insert(prev.hwnd_raw, updated);
                }
            }
            let z_after = if t.strict_topmost {
                HWND_TOPMOST
            } else {
                HWND_BOTTOM
            };
            // Even if the target is the same as before: Windows moves the windows of a monitor
            // that drops out to another one, and does not always move them back.
            let _ = SetWindowPos(
                hwnd,
                z_after,
                t.rect.x,
                t.rect.y,
                t.rect.width as i32,
                t.rect.height as i32,
                SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(hwnd, None, BOOL(0));
            active_names.push(t.output_name);
            continue;
        }

        let ex_style = if t.strict_topmost {
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
        } else {
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
        };
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            w!("PerdeonPosterSurfaceClass"),
            w!("Perdeon Poster"),
            WS_POPUP,
            t.rect.x,
            t.rect.y,
            t.rect.width as i32,
            t.rect.height as i32,
            None,
            None,
            hinstance,
            None,
        ) else {
            continue;
        };

        // Insert into WINDOW_MAP BEFORE ShowWindow so initial synchronous WM_PAINT already has pixels!
        let entry = Arc::new(WindowEntry {
            output_name: t.output_name.clone(),
            hwnd_raw: hwnd.0 as isize,
            width: t.width,
            height: t.height,
            bgra: bgra_arc,
            strict_topmost: t.strict_topmost,
        });
        if let Ok(mut guard) = WINDOW_MAP.lock() {
            if let Some(map) = guard.as_mut() {
                map.insert(hwnd.0 as isize, entry);
            }
        }

        let z_after = if t.strict_topmost {
            HWND_TOPMOST
        } else {
            HWND_BOTTOM
        };
        let _ = SetWindowPos(
            hwnd,
            z_after,
            t.rect.x,
            t.rect.y,
            t.rect.width as i32,
            t.rect.height as i32,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(hwnd, None, BOOL(0));
        active_names.push(t.output_name);
    }

    active_names.sort();
    if let Ok(mut names) = shared.active_names.lock() {
        *names = active_names;
    }
}

/// Keeps the session alive until the daemon has restored the display layout and dropped this host.
/// The process may be killed as soon as `WM_ENDSESSION` returns, and Windows itself stops waiting
/// after 5 seconds.
#[allow(unsafe_code)]
unsafe fn wait_for_daemon_shutdown(hwnd: HWND) {
    let turkish = HOST_STATE
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|s| s.tray_state.lock().ok().map(|t| t.turkish))
        .unwrap_or(false);
    let reason = if turkish {
        w!("Ekran düzeni geri yükleniyor.")
    } else {
        w!("The display layout is being restored.")
    };
    let _ = ShutdownBlockReasonCreate(hwnd, reason);
    let deadline = Instant::now() + Duration::from_millis(4500);
    // Messages must be served meanwhile: the layout change broadcasts to every window, the curtain
    // has to be removed, and WM_PERDEON_SHUTDOWN, turned into WM_QUIT, is the end of the wait.
    'wait: while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let left = left.as_millis() as u32;
        MsgWaitForMultipleObjectsEx(None, left, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                PostQuitMessage(0);
                break 'wait;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let _ = ShutdownBlockReasonDestroy(hwnd);
}

#[allow(unsafe_code)]
unsafe extern "system" fn control_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PERDEON_SYNC => {
            // Clone Arc<HostShared> and release HOST_STATE lock BEFORE calling Win32 window APIs!
            let shared = HOST_STATE.lock().ok().and_then(|g| g.clone());
            if let Some(shared) = shared {
                apply_desired_poster_windows(&shared);
            }
            LRESULT(0)
        }
        WM_PERDEON_CLEAR => {
            let shared = HOST_STATE.lock().ok().and_then(|g| g.clone());
            if let Some(shared) = shared {
                destroy_all_poster_hwnds(&shared);
            }
            LRESULT(0)
        }
        WM_PERDEON_TRAY_UPDATE => {
            let state = HOST_STATE
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .and_then(|s| s.tray_state.lock().ok().map(|t| t.clone()));
            if let Some(mut st) = state {
                st.announce = wparam.0 != 0;
                add_or_update_tray_icon(hwnd, &st, true);
            }
            LRESULT(0)
        }
        WM_PERDEON_TRAY_ICON => {
            let mouse_msg = (lparam.0 as u32) & 0xFFFF;
            if mouse_msg == WM_RBUTTONUP || mouse_msg == WM_LBUTTONUP || mouse_msg == WM_CONTEXTMENU
            {
                show_tray_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_PERDEON_SHUTDOWN => {
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_CLOSE => {
            // Sent by `taskkill` and installers. Ending only this thread would take the curtain
            // away and leave the daemon running, so ask the daemon for its normal shutdown.
            emit_session_event(NativeSessionEvent::ShutdownRequested);
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                let _ = clip_cursor(None);
                remove_tray_icon(hwnd);
                emit_session_event(NativeSessionEvent::ShutdownRequested);
                wait_for_daemon_shutdown(hwnd);
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            let ev = match wparam.0 as u32 {
                PBT_APMSUSPEND => Some(NativeSessionEvent::GoingToSleep),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => Some(NativeSessionEvent::WokeUp),
                _ => None,
            };
            if let Some(ev) = ev {
                emit_session_event(ev);
            }
            LRESULT(1)
        }
        WM_WTSSESSION_CHANGE => {
            let ev = match wparam.0 as u32 {
                WTS_SESSION_LOCK => Some(NativeSessionEvent::ScreenLocked),
                WTS_SESSION_UNLOCK => Some(NativeSessionEvent::ScreenUnlocked),
                _ => None,
            };
            if let Some(ev) = ev {
                emit_session_event(ev);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            emit_session_event(NativeSessionEvent::DisplayChanged);
            LRESULT(0)
        }
        _ => {
            let tb = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
            if tb != 0 && msg == tb {
                let state = HOST_STATE
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .and_then(|s| s.tray_state.lock().ok().map(|t| t.clone()))
                    .unwrap_or_default();
                add_or_update_tray_icon(hwnd, &state, false);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[allow(unsafe_code)]
unsafe extern "system" fn poster_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // The curtain stays until the daemon removes it; the control window handles the request.
        WM_CLOSE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_WINDOWPOSCHANGING => {
            // Keep Z-order pinned cleanly without calling SetWindowPos inside WM_PAINT.
            let entry = WINDOW_MAP
                .lock()
                .ok()
                .and_then(|g| g.as_ref().and_then(|m| m.get(&(hwnd.0 as isize)).cloned()));
            if let Some(entry) = entry {
                let wp = lparam.0 as *mut WINDOWPOS;
                if !wp.is_null() {
                    (*wp).hwndInsertAfter = if entry.strict_topmost {
                        HWND_TOPMOST
                    } else {
                        HWND_BOTTOM
                    };
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            // Clone Arc<WindowEntry> and drop WINDOW_MAP lock BEFORE calling GDI paint APIs!
            let entry = WINDOW_MAP
                .lock()
                .ok()
                .and_then(|g| g.as_ref().and_then(|m| m.get(&(hwnd.0 as isize)).cloned()));
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(entry) = entry {
                let required_len = (entry.width as usize)
                    .saturating_mul(entry.height as usize)
                    .saturating_mul(4);
                if entry.width > 0 && entry.height > 0 && entry.bgra.len() >= required_len {
                    let mut rc = RECT::default();
                    let (dst_w, dst_h) = if GetClientRect(hwnd, &mut rc).is_ok() {
                        ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
                    } else {
                        (entry.width as i32, entry.height as i32)
                    };
                    let bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: entry.width as i32,
                            // Negative height indicates a top-down DIB matching RGBA row order.
                            biHeight: -(entry.height as i32),
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..BITMAPINFOHEADER::default()
                        },
                        ..BITMAPINFO::default()
                    };
                    let _ = SetStretchBltMode(hdc, HALFTONE);
                    let _ = StretchDIBits(
                        hdc,
                        0,
                        0,
                        dst_w,
                        dst_h,
                        0,
                        0,
                        entry.width as i32,
                        entry.height as i32,
                        Some(entry.bgra.as_ptr() as *const _),
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn emit_session_event(ev: NativeSessionEvent) {
    if let Ok(g) = HOST_STATE.lock() {
        if let Some(shared) = g.as_ref() {
            if let Ok(tx) = shared.events_tx.lock() {
                let _ = tx.send(ev);
            }
        }
    }
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use super::fake_ccd::{self, config, Ccd};
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW};

    const ADAPTER: u64 = 0x1_0000_ABCD;

    /// A laptop panel (target 1) with a TV (target 2) to its left at 50 Hz.
    fn panel_and_tv() -> fake_ccd::Config {
        config(ADAPTER, &[(1, 0, 0, 60), (2, 1, -1920, 50)])
    }

    fn live() -> Vec<DisplayPlacement> {
        capture_display_config().unwrap().placements().to_vec()
    }

    fn saves(calls: &[SET_DISPLAY_CONFIG_FLAGS]) -> usize {
        calls
            .iter()
            .filter(|flags| flags.0 & SDC_SAVE_TO_DATABASE.0 != 0)
            .count()
    }

    #[test]
    fn leaving_the_mirror_selects_the_extended_desktop_for_the_next_restart() {
        fake_ccd::install(Ccd::new(&[1, 2], panel_and_tv()));
        let before = DisplayRestorePoint::capture().unwrap();
        before.rehearse().unwrap();

        enter_clone(&before).unwrap();
        assert!(capture_display_config().unwrap().has_mirrored_displays());
        assert!(windows_remembers_clone());

        assert!(leave_clone(Some(&before)).unwrap().is_empty());
        assert_eq!(live(), before.config().placements());
        assert!(!windows_remembers_clone());
        fake_ccd::with(|ccd| assert_eq!(saves(&ccd.calls), 0));
    }

    #[test]
    fn a_layout_the_user_never_saved_comes_back_and_stays_unsaved() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.saved_extended = config(ADAPTER, &[(1, 0, 0, 60), (2, 1, 1920, 60)]);
        fake_ccd::install(ccd);
        let before = DisplayRestorePoint::capture().unwrap();
        enter_clone(&before).unwrap();

        assert!(leave_clone(Some(&before)).unwrap().is_empty());
        assert_eq!(live(), before.config().placements());
        fake_ccd::with(|ccd| assert_eq!(saves(&ccd.calls), 0));
    }

    #[test]
    fn a_driver_restart_while_mirrored_does_not_prevent_the_exact_restore() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.saved_extended = config(ADAPTER, &[(1, 0, 0, 60), (2, 1, 1920, 60)]);
        fake_ccd::install(ccd);
        let before = DisplayRestorePoint::capture().unwrap();
        enter_clone(&before).unwrap();
        fake_ccd::with(|ccd| ccd.restart_driver(0x2_0000_1234));

        assert!(leave_clone(Some(&before)).unwrap().is_empty());
        let wanted = before.config().placements();
        assert!(layout_differences(wanted, &live()).is_empty());
    }

    #[test]
    fn a_monitor_plugged_in_while_mirrored_is_not_switched_off() {
        fake_ccd::install(Ccd::new(&[1, 2], panel_and_tv()));
        let before = DisplayRestorePoint::capture().unwrap();
        enter_clone(&before).unwrap();
        fake_ccd::with(|ccd| {
            ccd.connected.push(3);
            ccd.saved_extended = config(
                ADAPTER,
                &[(1, 0, 0, 60), (2, 1, -1920, 50), (3, 2, 1920, 60)],
            );
        });

        let differences = leave_clone(Some(&before)).unwrap();
        assert_eq!(
            differences,
            ["the connected displays have changed since".to_string()]
        );
        assert_eq!(live().len(), 3);
    }

    #[test]
    fn a_mirror_windows_only_claims_to_have_set_is_an_error() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.ignores_topology = true;
        fake_ccd::install(ccd);
        let before = DisplayRestorePoint::capture().unwrap();
        let err = enter_clone(&before).unwrap_err();
        assert!(
            matches!(&err, MirrorError::Failed(why) if why.contains("did not mirror")),
            "{err:?}"
        );
        assert_eq!(live(), before.config().placements());
    }

    #[test]
    fn a_switched_off_display_is_not_woken_by_a_mirror() {
        fake_ccd::install(Ccd::new(&[1, 2, 3], panel_and_tv()));
        let before = DisplayRestorePoint::capture().unwrap();
        assert_eq!(before.monitors().len(), 3);
        let err = enter_clone(&before).unwrap_err();
        assert!(
            matches!(&err, MirrorError::Refused(why) if why.contains("Monitor 3")),
            "{err:?}"
        );
        assert_eq!(live(), before.config().placements());
        fake_ccd::with(|ccd| assert_eq!(ccd.mode_sets(), 0));
    }

    #[test]
    fn an_output_without_a_monitor_does_not_count_as_a_switched_off_display() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.vacant = vec![3];
        ccd.forced = vec![4];
        fake_ccd::install(ccd);
        let before = DisplayRestorePoint::capture().unwrap();
        assert_eq!(before.monitors().len(), 2);
        enter_clone(&before).unwrap();
        assert!(leave_clone(Some(&before)).unwrap().is_empty());
        assert_eq!(live(), before.config().placements());

        // As part of the desktop it is a virtual screen, which has to come back as well.
        let virtual_screen = config(
            ADAPTER,
            &[(1, 0, 0, 60), (2, 1, -1920, 50), (4, 2, 1920, 60)],
        );
        fake_ccd::with(|ccd| ccd.live = virtual_screen);
        let before = DisplayRestorePoint::capture().unwrap();
        assert_eq!(before.monitors().len(), 3);
        before.rehearse().unwrap();
    }

    #[test]
    fn a_mirror_that_includes_another_display_is_rolled_back() {
        fake_ccd::install(Ccd::new(&[1, 2], panel_and_tv()));
        let before = DisplayRestorePoint::capture().unwrap();
        fake_ccd::with(|ccd| ccd.connected.push(3));
        assert!(matches!(enter_clone(&before), Err(MirrorError::Failed(_))));
        assert_eq!(live(), before.config().placements());
        assert!(!windows_remembers_clone());
    }

    #[test]
    fn partly_mirrored_displays_come_back_exactly() {
        let partial = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60), (3, 2, 1920, 50)]);
        let mut ccd = Ccd::new(&[1, 2, 3], partial);
        ccd.saved_extended = config(
            ADAPTER,
            &[(1, 0, 0, 60), (2, 1, 1920, 60), (3, 2, 3840, 50)],
        );
        fake_ccd::install(ccd);
        let users = DisplayRestorePoint::capture().unwrap();
        assert!(!users.mirrors_everything());
        leave_clone(None).unwrap();
        assert!(!capture_display_config().unwrap().has_mirrored_displays());

        assert!(restore_mirror(&users).unwrap().is_empty());
        assert_eq!(live(), users.config().placements());

        // Nothing is saved, because Windows would not mirror all displays after a restart.
        fake_ccd::with(|ccd| assert_eq!(saves(&ccd.calls), 0));

        // Windows would switch off a monitor the recorded layout does not mention.
        leave_clone(None).unwrap();
        fake_ccd::with(|ccd| ccd.connected.push(4));
        let applied = fake_ccd::with(|ccd| ccd.mode_sets());
        assert!(restore_mirror(&users).is_err());
        fake_ccd::with(|ccd| assert_eq!(ccd.mode_sets(), applied));
    }

    #[test]
    fn windows_only_remembers_a_partial_mirror_that_came_back_exactly() {
        let partial = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60), (3, 2, 1920, 50)]);
        for adjusts_layouts in [false, true] {
            let mut ccd = Ccd::new(&[1, 2, 3], partial.clone());
            ccd.saved_extended = config(ADAPTER, &[(1, 0, 0, 60), (2, 1, 1920, 60)]);
            ccd.adjusts_layouts = adjusts_layouts;
            fake_ccd::install(ccd);
            let users = DisplayRestorePoint::capture().unwrap();
            enter_clone(&users).unwrap();

            let differences = restore_mirror(&users).unwrap();
            assert_eq!(windows_remembers_clone(), adjusts_layouts);
            if adjusts_layouts {
                let warning = "Windows may mirror the displays again after a restart".to_string();
                assert!(differences.contains(&warning), "{differences:?}");
                fake_ccd::with(|ccd| assert_eq!(saves(&ccd.calls), 0));
            } else {
                assert!(differences.is_empty(), "{differences:?}");
                fake_ccd::with(Ccd::restart);
                assert_eq!(live(), users.config().placements());
            }
        }
    }

    #[test]
    fn only_a_mirror_of_all_connected_displays_can_be_left_to_windows() {
        let mirrored = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60)]);
        fake_ccd::install(Ccd::new(&[1, 2], mirrored.clone()));
        assert!(DisplayRestorePoint::capture().unwrap().mirrors_everything());
        fake_ccd::install(Ccd::new(&[1, 2, 3], mirrored));
        assert!(!DisplayRestorePoint::capture().unwrap().mirrors_everything());
    }

    #[test]
    fn a_mirror_left_by_a_crash_is_extended_without_a_restore_point() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.live = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60)]);
        ccd.remembered = DISPLAYCONFIG_TOPOLOGY_CLONE;
        fake_ccd::install(ccd);
        let names = stable_display_names(&name_candidates(&capture_display_config().unwrap()), &[]);
        assert_eq!(names, ["DISPLAY1", "DISPLAY2"]);

        leave_clone(None).unwrap();
        assert_eq!(live()[1].x, -1920);
        assert!(!windows_remembers_clone());
    }

    /// If selecting the extended desktop has no effect, the recorded layout is saved instead,
    /// because the next login would show the primary's content on the other display.
    #[test]
    fn windows_never_keeps_the_clone_as_its_choice_for_the_next_restart() {
        fake_ccd::install(Ccd::new(&[1, 2], panel_and_tv()));
        let before = DisplayRestorePoint::capture().unwrap();
        enter_clone(&before).unwrap();
        fake_ccd::with(|ccd| ccd.ignores_topology = true);

        assert!(leave_clone(Some(&before)).unwrap().is_empty());
        assert_eq!(live(), before.config().placements());
        assert!(!windows_remembers_clone());
        fake_ccd::with(|ccd| assert_eq!(saves(&ccd.calls), 1));
    }

    #[test]
    fn a_layout_without_resolutions_is_not_accepted_as_a_restore_point() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.live.modes.clear();
        fake_ccd::install(ccd);
        let err = DisplayRestorePoint::capture().err().unwrap();
        assert!(err.contains("monitor-1"), "{err}");
    }

    #[test]
    fn a_refused_change_is_an_error_even_if_only_some_displays_are_mirrored() {
        let partial = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60), (3, 2, 1920, 50)]);
        let mut ccd = Ccd::new(&[1, 2, 3], partial);
        ccd.locked = true;
        fake_ccd::install(ccd);
        assert!(leave_clone(None).unwrap_err().contains("EXTEND"));
    }

    #[test]
    fn staying_mirrored_is_an_error() {
        let mut ccd = Ccd::new(&[1, 2], panel_and_tv());
        ccd.live = config(ADAPTER, &[(1, 0, 0, 60), (2, 0, 0, 60)]);
        ccd.ignores_topology = true;
        fake_ccd::install(ccd);
        assert!(leave_clone(None).is_err());
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting until {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(hwnd: isize, msg: u32, wparam: usize) {
        unsafe { SendMessageW(HWND(hwnd as *mut _), msg, WPARAM(wparam), LPARAM(0)) };
    }

    /// `taskkill` without `/F` sends WM_CLOSE to every top-level window of the process.
    #[test]
    fn a_close_request_asks_the_daemon_to_quit_and_keeps_the_curtain_until_then() {
        let _guard = fake_ccd::only_host();
        let host = Win32PosterHost::start().unwrap();
        host.sync_targets(vec![Win32PosterTarget {
            output_name: "DISPLAY2".into(),
            rect: NativeRect {
                x: 0,
                y: 0,
                width: 16,
                height: 16,
            },
            strict_topmost: false,
            width: 16,
            height: 16,
            bgra_pixels: Arc::new(vec![0; 16 * 16 * 4]),
        }])
        .unwrap();
        wait_until("the curtain is up", || !host.active_outputs().is_empty());
        let curtain = *WINDOW_MAP
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|windows| windows.keys().next())
            .unwrap();

        send(curtain, WM_CLOSE, 0);
        send(host.control_hwnd, WM_CLOSE, 0);

        assert!(host
            .drain_events()
            .contains(&NativeSessionEvent::ShutdownRequested));
        assert!(unsafe { IsWindow(HWND(curtain as *mut _)) }.as_bool());
        assert_eq!(host.active_outputs(), ["DISPLAY2"]);
        drop(host);
        assert!(!unsafe { IsWindow(HWND(curtain as *mut _)) }.as_bool());
    }

    /// Windows may end the process as soon as the message returns, so it must not return before the
    /// daemon has put the layout back and dropped the host.
    #[test]
    fn the_end_of_the_session_waits_for_the_daemon() {
        let _guard = fake_ccd::only_host();
        let host = Win32PosterHost::start().unwrap();
        let control = host.control_hwnd;
        let session_end = thread::spawn(move || send(control, WM_ENDSESSION, 1));

        wait_until("the daemon is asked to quit", || {
            host.drain_events()
                .contains(&NativeSessionEvent::ShutdownRequested)
        });
        thread::sleep(Duration::from_millis(300));
        assert!(!session_end.is_finished(), "returned before the restore");
        // The daemon still removes its curtain and may update the tray in the meantime.
        host.clear_all();

        let restored = Instant::now();
        drop(host);
        session_end.join().unwrap();
        assert!(restored.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_cancelled_session_end_changes_nothing() {
        let _guard = fake_ccd::only_host();
        let host = Win32PosterHost::start().unwrap();
        send(host.control_hwnd, WM_ENDSESSION, 0);
        assert!(host.drain_events().is_empty());
    }

    #[test]
    fn adapter_ids_survive_the_round_trip() {
        let luid = LUID {
            LowPart: 0xFEDC_BA98,
            HighPart: -2,
        };
        let back = key_luid(luid_key(luid));
        assert_eq!((back.LowPart, back.HighPart), (luid.LowPart, luid.HighPart));
    }
}
