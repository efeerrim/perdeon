//! macOS 12+ (Apple Silicon & Intel) native CoreGraphics / AppKit safe wrapper layer.
//!
//! Safety & Apple ecosystem compliance:
//! - Uses ONLY public Apple frameworks (`CoreGraphics`, `ApplicationServices`, `CoreFoundation`,
//!   `AppKit`, `Foundation`, `libSystem`).
//! - Zero private Apple APIs, zero SIP disable requirements, zero Screen Recording requirement.
//! - Accessibility permission (`AXIsProcessTrusted`) is explicitly checked and ONLY required for
//!   the strict pointer guard (`CGEventTap`). The standard pointer guard (`PointerFollower`), display
//!   discovery, CoreGraphics hardware mirroring, non-activating `NSPanel` poster overlays,
//!   `NSStatusItem` menu bar controls, `NSWorkspace` sleep/wake, distributed screen lock/unlock, and
//!   `CGDisplayRegisterReconfigurationCallback` operate without Accessibility.
//! - Display configuration transactions use `CGConfigureOption::ConfigureForSession` so rebooting
//!   or crashing never leaves corrupted persistent display preferences.
//! - `run_macos_main_loop` executes `NSApplication` (`Accessory` policy — no Dock icon) directly
//!   on the OS main thread while the Tokio daemon runs on a dedicated worker thread, waking the
//!   main thread instantaneously via `dispatch_async_f(&_dispatch_main_q, ...)`.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use core_foundation::base::{CFRelease, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_foundation::string::CFString;
use core_graphics::display::{
    CGConfigureOption, CGDirectDisplayID, CGDisplay, CGDisplayConfigRef, CGDisplayMode,
};
use core_graphics::event::CGEvent;
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{declare_class, msg_send, msg_send_id, mutability, sel, ClassType, DeclaredClass};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSBackingStoreType, NSBitmapImageRep, NSCellImagePosition, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSDeviceRGBColorSpace, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSImage, NSImageScaling, NSImageView, NSMenu, NSMenuItem, NSPanel,
    NSRunningApplication, NSScreen, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace, NSWorkspaceDidWakeNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    MainThreadMarker, NSData, NSDistributedNotificationCenter, NSLocale, NSNotification, NSObject,
    NSPoint, NSRect, NSSize, NSString,
};

use crate::placement::{
    displays_with_other_mode, layout_differences, DisplayPlacement, MirrorError,
};
use crate::{
    clamp_point_to_allowed_rects, macos_rotation_to_degrees, tray_menu_labels, NativeDisplay,
    NativePermissionInfo, NativeRect, NativeSessionEvent, NativeTrayAction, NativeTrayState,
};

// ---------------------------------------------------------------------------
// Public Apple framework C symbols (CoreGraphics, ApplicationServices, CoreFoundation, libSystem)
// ---------------------------------------------------------------------------

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(
        max_displays: u32,
        online_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> i32;
    fn CGWindowLevelForKey(key: i32) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: bool) -> i32;
    fn CGDisplayRegisterReconfigurationCallback(
        callback: extern "C" fn(CGDirectDisplayID, u32, *mut c_void),
        user_info: *mut c_void,
    ) -> i32;
    fn CGDisplayRemoveReconfigurationCallback(
        callback: extern "C" fn(CGDirectDisplayID, u32, *mut c_void),
        user_info: *mut c_void,
    ) -> i32;

    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: unsafe extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGEventSetLocation(event: *mut c_void, location: CGPoint);
    fn CGWarpMouseCursorPosition(new_cursor_position: CGPoint) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(
        allocator: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFMachPortInvalidate(port: *mut c_void);
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRemoveSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn proc_listallpids(buffer: *mut c_void, buffersize: c_int) -> c_int;
    fn proc_pidinfo(
        pid: c_int,
        flavor: c_int,
        arg: u64,
        buffer: *mut c_void,
        buffersize: c_int,
    ) -> c_int;
    fn proc_name(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
}

const PROC_PIDTBSDINFO: c_int = 3;
const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
/// `kCGDesktopIconWindowLevelKey` and `kCGScreenSaverWindowLevelKey` from `CGWindowLevel.h`. The
/// icons are a layer of their own above the wallpaper, whose key is 2.
const K_CG_DESKTOP_ICON_WINDOW_LEVEL_KEY: i32 = 18;
const K_CG_SCREEN_SAVER_WINDOW_LEVEL_KEY: i32 = 13;
/// `kCGDisplayBeginConfigurationFlag` — emitted before a display reconfiguration finishes.
const K_CG_DISPLAY_BEGIN_CONFIGURATION_FLAG: u32 = 1 << 0;

// CGEventTap constants (public CoreGraphics CGEventTypes.h)
const K_CG_SESSION_EVENT_TAP: u32 = 1;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
const K_CG_EVENT_RIGHT_MOUSE_DRAGGED: u32 = 7;
const K_CG_EVENT_OTHER_MOUSE_DRAGGED: u32 = 27;
const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

// ---------------------------------------------------------------------------
// Accessibility permission checks & optional user prompt
// ---------------------------------------------------------------------------

/// Checks whether macOS Accessibility permission is granted for the current process
/// (silent, non-prompting — safe for background daemon polling).
#[allow(unsafe_code)]
pub fn is_accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// Whether this macOS keeps the permission under "System & App Protection Override", where the user
/// has to add an app with the + button. Since macOS 27.3 there is no question any more, and
/// "Accessibility" lists assistive apps only.
pub fn permission_is_an_override() -> bool {
    has_override_page(&os_version())
}

fn has_override_page(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (27, 3)
}

/// Such as "27.3" or "14.6.1", empty if macOS does not tell.
#[allow(unsafe_code)]
fn os_version() -> String {
    let mut buffer = [0u8; 32];
    let mut length = buffer.len();
    // SAFETY: the buffer is as long as `length` says, and macOS writes no more than that.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if failed != 0 {
        return String::new();
    }
    let text = &buffer[..length.min(buffer.len())];
    String::from_utf8_lossy(text.split(|b| *b == 0).next().unwrap_or(text)).into_owned()
}

/// Checks Accessibility permission and optionally asks macOS to display the system prompt
/// directing the user to `System Settings -> Privacy & Security -> Accessibility`.
/// Never call with `prompt = true` from an unattended background loop; reserve for explicit
/// user interactions (GUI button / interactive CLI).
#[allow(unsafe_code)]
pub fn check_accessibility_with_prompt(prompt: bool) -> bool {
    if !prompt {
        return is_accessibility_trusted();
    }
    let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
    let val = CFBoolean::true_value();
    let dict = CFDictionary::from_CFType_pairs(&[(key, val)]);
    unsafe { AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef() as *const c_void) }
}

// ---------------------------------------------------------------------------
// CoreGraphics display discovery, snapshot & atomic session-scoped layout
// ---------------------------------------------------------------------------

/// Enumerates ALL online displays via `CGGetOnlineDisplayList` so hardware-mirrored secondary
/// displays remain visible in `ScreenTopology` (unlike `CGGetActiveDisplayList`, which hides
/// mirrored secondaries and traps Perdeon in mirror mode!).
#[allow(unsafe_code)]
pub fn online_display_ids() -> Result<Vec<CGDirectDisplayID>, String> {
    let mut count: u32 = 0;
    let err = unsafe { CGGetOnlineDisplayList(0, std::ptr::null_mut(), &mut count) };
    if err != 0 {
        return Err(format!(
            "CGGetOnlineDisplayList(count) failed: CGError({err})"
        ));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut ids = vec![0u32; count as usize];
    let mut actual: u32 = 0;
    let err = unsafe { CGGetOnlineDisplayList(count, ids.as_mut_ptr(), &mut actual) };
    if err != 0 {
        return Err(format!("CGGetOnlineDisplayList failed: CGError({err})"));
    }
    ids.truncate(actual as usize);
    Ok(ids)
}

/// Queries online displays via public CoreGraphics (`CGGetOnlineDisplayList` + `CGDisplayBounds`
/// + `CGDisplayCopyDisplayMode` + Retina pixel scaling).
pub fn query_displays() -> Result<Vec<NativeDisplay>, String> {
    let ids = online_display_ids()?;
    let mut out = Vec::with_capacity(ids.len());

    for id in ids {
        let disp = CGDisplay::new(id);
        let is_main = disp.is_main();
        let is_mirrored = disp.is_in_mirror_set();
        let rotation_degrees = macos_rotation_to_degrees(disp.rotation());

        let (refresh_hz, scale_factor) = match disp.display_mode() {
            Some(mode) => {
                let hz = mode.refresh_rate();
                let w = mode.width().max(1) as f64;
                let pw = mode.pixel_width().max(1) as f64;
                let scale = (pw / w).clamp(1.0, 4.0);
                (if hz > 1.0 { hz } else { 60.0 }, scale)
            }
            None => (60.0, 1.0),
        };

        let name = if disp.is_builtin() {
            format!("Built-in-{id}")
        } else {
            format!("Display-{id}")
        };

        out.push(NativeDisplay {
            id: format!("cg:{id}"),
            numeric_id: id,
            name,
            connected: disp.is_online(),
            is_primary: is_main,
            bounds: display_bounds(&disp),
            refresh_hz,
            scale_factor,
            rotation_degrees,
            is_mirrored,
        });
    }

    Ok(out)
}

/// Mirroring, position, resolution and refresh rate of every online display, for clean rollback.
/// Rotation is only recorded: macOS has no public call to change it, and mirroring keeps it.
#[derive(Clone)]
pub struct MacOsDisplaySnapshot {
    displays: Vec<SavedDisplay>,
    placements: Vec<DisplayPlacement>,
}

#[derive(Clone)]
struct SavedDisplay {
    id: CGDirectDisplayID,
    /// Display whose picture is shown here, `0` if it has its own.
    mirror_of: CGDirectDisplayID,
    mode: Option<CGDisplayMode>,
}

impl MacOsDisplaySnapshot {
    pub fn placements(&self) -> &[DisplayPlacement] {
        &self.placements
    }

    pub fn has_mirrored_displays(&self) -> bool {
        self.displays.iter().any(|d| d.mirror_of != 0)
    }

    /// Whether every display in `ids` shows the picture of `master`.
    pub fn all_mirror(&self, ids: &[u32], master: u32) -> bool {
        self.placement(master).is_some_and(|m| {
            ids.iter()
                .all(|&id| self.placement(id).is_some_and(|p| p.shows_same_picture(m)))
        })
    }

    pub fn is_mirroring(&self, id: u32) -> bool {
        self.displays.iter().any(|d| d.id == id && d.mirror_of != 0)
    }

    pub fn origin(&self, id: u32) -> Option<(i32, i32)> {
        self.placement(id).map(|p| (p.x, p.y))
    }

    fn placement(&self, id: u32) -> Option<&DisplayPlacement> {
        let index = self.displays.iter().position(|d| d.id == id)?;
        self.placements.get(index)
    }
}

/// Captures the current layout across ALL online CoreGraphics displays.
pub fn capture_display_snapshot() -> Result<MacOsDisplaySnapshot, String> {
    let mut displays = Vec::new();
    let mut placements = Vec::new();
    for id in online_display_ids()? {
        let d = CGDisplay::new(id);
        let mirror_of = d.mirrors_display();
        let source = if mirror_of == 0 { id } else { mirror_of };
        let bounds = display_bounds(&d);
        let mode = d.display_mode();
        placements.push(DisplayPlacement {
            display: format!("cg:{id}"),
            source: format!("cg:{source}"),
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            pixel_width: mode.as_ref().map_or(0, |m| m.pixel_width() as u32),
            pixel_height: mode.as_ref().map_or(0, |m| m.pixel_height() as u32),
            refresh_mhz: mode
                .as_ref()
                .map_or(0, |m| (m.refresh_rate() * 1000.0).round() as u32),
            rotation_degrees: macos_rotation_to_degrees(d.rotation()),
        });
        displays.push(SavedDisplay {
            id,
            mirror_of,
            mode,
        });
    }
    Ok(MacOsDisplaySnapshot {
        displays,
        placements,
    })
}

/// Desktop area shown on a display, which for a mirrored display is that of its master.
fn display_bounds(display: &CGDisplay) -> NativeRect {
    let bounds = match display.mirrors_display() {
        0 => display.bounds(),
        master => CGDisplay::new(master).bounds(),
    };
    NativeRect {
        x: bounds.origin.x.round() as i32,
        y: bounds.origin.y.round() as i32,
        width: bounds.size.width.max(0.0).round() as u32,
        height: bounds.size.height.max(0.0).round() as u32,
    }
}

/// Runs `change` as one atomic transaction that lasts until the login session ends. Any failure
/// cancels all of it.
fn configure_displays(
    change: impl FnOnce(&CGDisplayConfigRef) -> Result<(), String>,
) -> Result<(), String> {
    let main = CGDisplay::main();
    let config = main
        .begin_configuration()
        .map_err(|e| format!("CGBeginDisplayConfiguration failed: CGError({e})"))?;
    if let Err(err) = change(&config) {
        let _ = main.cancel_configuration(&config);
        return Err(err);
    }
    main.complete_configuration(&config, CGConfigureOption::ConfigureForSession)
        .map_err(|e| format!("CGCompleteDisplayConfiguration failed: CGError({e})"))
}

fn set_mirror_master(config: &CGDisplayConfigRef, id: u32, master: u32) -> Result<(), String> {
    let master_display = match master {
        0 => CGDisplay::null_display(),
        _ => CGDisplay::new(master),
    };
    CGDisplay::new(id)
        .configure_display_mirror_of_display(config, &master_display)
        .map_err(|e| {
            format!("CGConfigureDisplayMirrorOfDisplay({id}, {master}) failed: CGError({e})")
        })
}

fn set_mode(config: &CGDisplayConfigRef, id: u32, mode: &CGDisplayMode) -> Result<(), String> {
    CGDisplay::new(id)
        .configure_display_with_display_mode(config, mode)
        .map_err(|e| format!("CGConfigureDisplayWithDisplayMode({id}) failed: CGError({e})"))
}

fn set_origins(config: &CGDisplayConfigRef, origins: &[(u32, i32, i32)]) -> Result<(), String> {
    for &(id, x, y) in origins {
        CGDisplay::new(id)
            .configure_display_origin(config, x, y)
            .map_err(|e| {
                format!("CGConfigureDisplayOrigin({id}, {x}, {y}) failed: CGError({e})")
            })?;
    }
    Ok(())
}

/// Polls the layout until it is as wanted, for at most `limit`.
fn wait_for_layout(
    limit: Duration,
    wanted: impl Fn(&MacOsDisplaySnapshot) -> bool,
) -> Result<MacOsDisplaySnapshot, String> {
    let deadline = Instant::now() + limit;
    loop {
        let now = capture_display_snapshot()?;
        if wanted(&now) || Instant::now() >= deadline {
            return Ok(now);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Mirrors `master` on all displays in `ids` in one session-scoped transaction and verifies it.
pub fn mirror_displays(ids: &[u32], master: u32) -> Result<(), MirrorError> {
    configure_displays(|config| {
        ids.iter()
            .try_for_each(|&id| set_mirror_master(config, id, master))
    })
    .map_err(MirrorError::Refused)?;
    let now = wait_for_layout(Duration::from_secs(2), |now| now.all_mirror(ids, master))
        .map_err(MirrorError::Failed)?;
    if now.all_mirror(ids, master) {
        Ok(())
    } else {
        Err(MirrorError::Failed(
            "macOS accepted the request, but the displays are not mirrored".to_string(),
        ))
    }
}

/// Gives the displays in `origins` their own picture at these positions and, if `before` is known,
/// the resolution and refresh rate they had then. Returns what still differs; an error means that
/// at least one of them is still mirrored.
pub fn extend_displays(
    origins: &[(u32, i32, i32)],
    before: Option<&MacOsDisplaySnapshot>,
) -> Result<Vec<String>, String> {
    configure_displays(|config| {
        for &(id, _, _) in origins {
            // Only secondaries can be taken out of a mirroring set, not the display they follow.
            if CGDisplay::new(id).mirrors_display() != 0 {
                set_mirror_master(config, id, 0)?;
            }
        }
        set_origins(config, origins)
    })?;
    let split =
        |now: &MacOsDisplaySnapshot| origins.iter().all(|&(id, _, _)| !now.is_mirroring(id));
    if !split(&wait_for_layout(Duration::from_secs(2), split)?) {
        return Err("macOS accepted the request, but the displays are still mirrored".to_string());
    }

    let mut differences = Vec::new();
    if let Some(before) = before {
        differences.extend(restore_display_modes(before, origins).err());
    }
    differences.extend(differences_from(origins, before)?);
    Ok(differences)
}

/// Changing a mode inside a mirroring set can alter its other members, so modes are only restored
/// once the displays are separate. Sizes affect positions, hence the origins are set again.
fn restore_display_modes(
    before: &MacOsDisplaySnapshot,
    origins: &[(u32, i32, i32)],
) -> Result<(), String> {
    let now = capture_display_snapshot()?;
    let changed = displays_with_other_mode(&before.placements, &now.placements);
    let modes: Vec<(u32, &CGDisplayMode)> = before
        .displays
        .iter()
        .zip(&before.placements)
        .filter(|(d, p)| d.mirror_of == 0 && !now.is_mirroring(d.id) && changed.contains(p))
        .filter_map(|(d, _)| Some((d.id, d.mode.as_ref()?)))
        .collect();
    if modes.is_empty() {
        return Ok(());
    }
    configure_displays(|config| {
        for (id, mode) in modes {
            set_mode(config, id, mode)?;
        }
        set_origins(config, origins)
    })
}

/// Stages everything a restore may have to do and cancels it, so nothing changes. Shows whether
/// macOS accepts the recorded positions and modes.
pub fn rehearse_restore(snapshot: &MacOsDisplaySnapshot) -> Result<(), String> {
    const STAGED: &str = "staged";
    let staged = configure_displays(|config| {
        for (d, p) in snapshot.displays.iter().zip(&snapshot.placements) {
            if d.mirror_of == 0 {
                if let Some(mode) = &d.mode {
                    set_mode(config, d.id, mode)?;
                }
                set_origins(config, &[(d.id, p.x, p.y)])?;
            }
        }
        Err(STAGED.to_string())
    });
    staged.or_else(|err| if err == STAGED { Ok(()) } else { Err(err) })
}

/// Reads the layout back and compares it with the wanted positions and earlier modes.
fn differences_from(
    origins: &[(u32, i32, i32)],
    before: Option<&MacOsDisplaySnapshot>,
) -> Result<Vec<String>, String> {
    let compare = |now: &MacOsDisplaySnapshot| {
        let mut wanted = Vec::new();
        let mut actual = Vec::new();
        for &(id, x, y) in origins {
            let Some(shown) = now.placement(id) else {
                continue;
            };
            let base = before.and_then(|b| b.placement(id)).unwrap_or(shown);
            wanted.push(DisplayPlacement {
                x,
                y,
                ..base.clone()
            });
            actual.push(shown.clone());
        }
        layout_differences(&wanted, &actual)
    };
    let now = wait_for_layout(Duration::from_millis(500), |now| compare(now).is_empty())?;
    Ok(compare(&now))
}

/// Puts back mirroring, positions and modes of all displays that are still connected. Anything that
/// cannot be restored, or is not as recorded when read back, is an error.
pub fn restore_display_snapshot(snapshot: &MacOsDisplaySnapshot) -> Result<(), String> {
    let online = online_display_ids()?;
    let saved: Vec<(&SavedDisplay, &DisplayPlacement)> = snapshot
        .displays
        .iter()
        .zip(&snapshot.placements)
        .filter(|(d, _)| online.contains(&d.id))
        .collect();
    if saved.is_empty() {
        return Ok(());
    }
    // Moving a mirrored display takes it out of its mirroring set, so only the others get a place.
    let origins: Vec<(u32, i32, i32)> = saved
        .iter()
        .filter(|(d, _)| d.mirror_of == 0)
        .map(|(d, p)| (d.id, p.x, p.y))
        .collect();
    configure_displays(|config| {
        for (d, _) in &saved {
            let wanted = if online.contains(&d.mirror_of) {
                d.mirror_of
            } else {
                0
            };
            if CGDisplay::new(d.id).mirrors_display() != wanted {
                set_mirror_master(config, d.id, wanted)?;
            }
        }
        set_origins(config, &origins)
    })?;
    restore_display_modes(snapshot, &origins)?;
    let mut differences = differences_from(&origins, Some(snapshot))?;
    let now = capture_display_snapshot()?;
    for (d, p) in &saved {
        if online.contains(&d.mirror_of) && !now.all_mirror(&[d.id], d.mirror_of) {
            differences.push(format!("{} is no longer mirrored", p.display));
        }
    }
    if differences.is_empty() {
        Ok(())
    } else {
        Err(differences.join("; "))
    }
}

// ---------------------------------------------------------------------------
// Strict pointer guard: a CGEventTap holds every movement back (needs Accessibility)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct TapConfinementState {
    active: bool,
    allowed: Vec<NativeRect>,
    fallback: NativeRect,
    tap_port_raw: usize,
}

static TAP_CONFINEMENT: Mutex<Option<TapConfinementState>> = Mutex::new(None);

/// Puts the pointer back to the nearest allowed place if it is outside. Reading and moving the pointer
/// needs no permission. `CGAssociateMouseAndMouseCursorPosition(true)` ends the quarter of a second in
/// which macOS would ignore the mouse after that.
#[allow(unsafe_code)]
pub fn clamp_pointer_if_outside(
    allowed_rects: &[NativeRect],
    fallback_primary: NativeRect,
) -> Result<bool, String> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState)
        .map_err(|()| "CGEventSource::new failed".to_string())?;
    let ev = CGEvent::new(source).map_err(|()| "CGEvent::new failed".to_string())?;
    let loc = ev.location();
    if let Some((cx, cy)) =
        clamp_point_to_allowed_rects(loc.x, loc.y, allowed_rects, fallback_primary)
    {
        CGDisplay::warp_mouse_cursor_position(CGPoint::new(cx, cy))
            .map_err(|e| format!("CGWarpMouseCursorPosition failed: CGError({e})"))?;
        unsafe {
            let _ = CGAssociateMouseAndMouseCursorPosition(true);
        }
        return Ok(true);
    }
    Ok(false)
}

#[allow(unsafe_code)]
unsafe extern "C" fn cg_event_tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: *mut c_void,
    _user_info: *mut c_void,
) -> *mut c_void {
    if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        if let Ok(guard) = TAP_CONFINEMENT.lock() {
            if let Some(st) = guard.as_ref() {
                if st.active && st.tap_port_raw != 0 {
                    CGEventTapEnable(st.tap_port_raw as *mut c_void, true);
                }
            }
        }
        return event;
    }

    if event.is_null() {
        return event;
    }

    let snapshot = TAP_CONFINEMENT
        .lock()
        .ok()
        .and_then(|g| g.as_ref().filter(|s| s.active).cloned());
    if let Some(st) = snapshot {
        let loc = CGEventGetLocation(event as *const c_void);
        if let Some((cx, cy)) = clamp_point_to_allowed_rects(loc.x, loc.y, &st.allowed, st.fallback)
        {
            let clamped = CGPoint::new(cx, cy);
            CGEventSetLocation(event, clamped);
            let _ = CGWarpMouseCursorPosition(clamped);
            let _ = CGAssociateMouseAndMouseCursorPosition(true);
        }
    }
    event
}

struct MainThreadEventTap {
    mach_port: *mut c_void,
    run_loop_source: *mut c_void,
}

impl MainThreadEventTap {
    #[allow(unsafe_code)]
    fn install_on_main_runloop() -> Option<Self> {
        if !is_accessibility_trusted() {
            return None;
        }
        let mask: u64 = (1u64 << K_CG_EVENT_MOUSE_MOVED)
            | (1u64 << K_CG_EVENT_LEFT_MOUSE_DRAGGED)
            | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DRAGGED)
            | (1u64 << K_CG_EVENT_OTHER_MOUSE_DRAGGED);

        unsafe {
            let port = CGEventTapCreate(
                K_CG_SESSION_EVENT_TAP,
                K_CG_HEAD_INSERT_EVENT_TAP,
                K_CG_EVENT_TAP_OPTION_DEFAULT,
                mask,
                cg_event_tap_callback,
                std::ptr::null_mut(),
            );
            if port.is_null() {
                return None;
            }
            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
            if source.is_null() {
                CFMachPortInvalidate(port);
                CFRelease(port as *const c_void);
                return None;
            }
            let rl = CFRunLoop::get_main();
            CFRunLoopAddSource(
                rl.as_concrete_TypeRef() as *mut c_void,
                source,
                kCFRunLoopCommonModes as *const c_void,
            );
            CGEventTapEnable(port, true);
            Some(Self {
                mach_port: port,
                run_loop_source: source,
            })
        }
    }

    #[allow(unsafe_code)]
    fn teardown(self) {
        unsafe {
            CGEventTapEnable(self.mach_port, false);
            let rl = CFRunLoop::get_main();
            CFRunLoopRemoveSource(
                rl.as_concrete_TypeRef() as *mut c_void,
                self.run_loop_source,
                kCFRunLoopCommonModes as *const c_void,
            );
            CFMachPortInvalidate(self.mach_port);
            CFRelease(self.run_loop_source as *const c_void);
            CFRelease(self.mach_port as *const c_void);
        }
    }
}

// ---------------------------------------------------------------------------
// Standard pointer guard: puts the pointer back after it has left (no permission)
// ---------------------------------------------------------------------------

/// How often the pointer is looked at while the mouse moves. It is on a poster for no longer than this.
const POINTER_CHECK_EVERY: Duration = Duration::from_millis(3);
/// How long the pointer is looked at after the last movement macOS has told about. Movements over a
/// window of Perdeon itself, such as the poster, are not among those.
const POINTER_CHECK_AFTER_MOVE: Duration = Duration::from_millis(150);

struct FollowerState {
    allowed: Vec<NativeRect>,
    fallback: NativeRect,
    awake_until: Instant,
    asleep: bool,
    ended: bool,
}

struct FollowerShared {
    state: Mutex<FollowerState>,
    changed: Condvar,
}

impl FollowerShared {
    /// Changes the state and lets the pointer be looked at from now on.
    fn wake(&self, change: impl FnOnce(&mut FollowerState)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        state.awake_until = Instant::now() + POINTER_CHECK_AFTER_MOVE;
        if state.asleep {
            self.changed.notify_one();
        }
    }

    fn follow(&self) {
        // SAFETY: only changes how the scheduler treats the calling thread.
        #[allow(unsafe_code)]
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
        loop {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            while !state.ended && Instant::now() >= state.awake_until {
                state.asleep = true;
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                state.asleep = false;
            }
            if state.ended {
                return;
            }
            // Someone who pushes against the edge comes back at once.
            if let Ok(true) = clamp_pointer_if_outside(&state.allowed, state.fallback) {
                state.awake_until = Instant::now() + POINTER_CHECK_AFTER_MOVE;
            }
            drop(state);
            thread::sleep(POINTER_CHECK_EVERY);
        }
    }
}

/// Keeps the pointer off the posters without a permission. macOS tells every app when the mouse moves,
/// but lets only trusted ones hold it back, so the pointer is put back after it has left. A thread of
/// its own does that, because the main one can be busy with a large picture. It sleeps while the mouse
/// rests.
struct PointerFollower {
    shared: Arc<FollowerShared>,
    monitor: Option<Retained<AnyObject>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl PointerFollower {
    /// Only for the main thread, where macOS calls the monitor.
    #[allow(unsafe_code)]
    fn start(allowed: Vec<NativeRect>, fallback: NativeRect) -> Result<Self, String> {
        let shared = Arc::new(FollowerShared {
            state: Mutex::new(FollowerState {
                allowed,
                fallback,
                awake_until: Instant::now() + POINTER_CHECK_AFTER_MOVE,
                asleep: false,
                ended: false,
            }),
            changed: Condvar::new(),
        });
        let worker = {
            let shared = shared.clone();
            thread::Builder::new()
                .name("perdeon-pointer".into())
                .spawn(move || shared.follow())
                .map_err(|e| format!("The pointer thread did not start: {e}"))?
        };
        let moves = NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDragged;
        let on_move = {
            let shared = shared.clone();
            RcBlock::new(move |_: NonNull<NSEvent>| shared.wake(|_| ()))
        };
        // SAFETY: AppKit copies the block, and what it holds lives as long as the block.
        let monitor =
            unsafe { NSEvent::addGlobalMonitorForEventsMatchingMask_handler(moves, &on_move) };
        Ok(Self {
            shared,
            monitor,
            worker: Some(worker),
        })
    }

    fn set_area(&self, allowed: Vec<NativeRect>, fallback: NativeRect) {
        self.shared.wake(|state| {
            state.allowed = allowed;
            state.fallback = fallback;
        });
    }
}

impl Drop for PointerFollower {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if let Some(monitor) = self.monitor.take() {
            // SAFETY: AppKit returned this object for exactly this call.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        self.shared.wake(|state| state.ended = true);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Where the pointer may be, and how that is ensured.
#[derive(Debug, Clone)]
pub struct PointerOrder {
    pub allowed: Vec<NativeRect>,
    pub fallback: NativeRect,
    /// Hold every movement back with an event tap. Without the permission the pointer is put back.
    pub strict: bool,
}

/// What keeps the pointer in its area at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKeeper {
    EventTap,
    Follower,
}

// ---------------------------------------------------------------------------
// UID-filtered process discovery via libproc (works headless & GUI)
// ---------------------------------------------------------------------------

/// Lists running processes owned by the current effective UID via `libproc` (`proc_listallpids` +
/// `PROC_PIDTBSDINFO` + `proc_pidpath`/`proc_name`).
#[allow(unsafe_code)]
pub fn user_processes() -> Vec<(u32, u32, String)> {
    let my_uid = unsafe { libc::geteuid() };
    let self_pid = std::process::id() as c_int;

    let estimated = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    if estimated <= 0 {
        return Vec::new();
    }
    let cap = (estimated as usize).saturating_add(128);
    let mut pids = vec![0 as c_int; cap];
    // Unlike most libproc calls, this one returns the number of PIDs, not of bytes.
    let count = unsafe {
        proc_listallpids(
            pids.as_mut_ptr() as *mut c_void,
            (pids.len() * std::mem::size_of::<c_int>()) as c_int,
        )
    };
    if count <= 0 {
        return Vec::new();
    }
    pids.truncate(count as usize);

    let mut names = Vec::new();
    let mut path_buf = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
    let mut name_buf = [0u8; 256];

    for pid in pids {
        if pid <= 0 || pid == self_pid {
            continue;
        }
        let mut bsd_info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let bsd_sz = std::mem::size_of::<libc::proc_bsdinfo>() as c_int;
        let got = unsafe {
            proc_pidinfo(
                pid,
                PROC_PIDTBSDINFO,
                0,
                (&mut bsd_info as *mut libc::proc_bsdinfo) as *mut c_void,
                bsd_sz,
            )
        };
        if got != bsd_sz || bsd_info.pbi_uid != my_uid {
            continue;
        }

        let path_len = unsafe {
            proc_pidpath(
                pid,
                path_buf.as_mut_ptr() as *mut c_void,
                path_buf.len() as u32,
            )
        };
        let proc_str = if path_len > 0 {
            let slice = &path_buf[..(path_len as usize).min(path_buf.len())];
            let full = String::from_utf8_lossy(slice);
            Path::new(full.trim_end_matches('\0'))
                .file_name()
                .and_then(|f| f.to_str())
                .map(ToString::to_string)
        } else {
            let nlen = unsafe {
                proc_name(
                    pid,
                    name_buf.as_mut_ptr() as *mut c_void,
                    name_buf.len() as u32,
                )
            };
            if nlen > 0 {
                let cstr = unsafe { CStr::from_ptr(name_buf.as_ptr() as *const c_char) };
                Some(cstr.to_string_lossy().into_owned())
            } else {
                None
            }
        };

        if let Some(s) = proc_str {
            names.push((pid as u32, bsd_info.pbi_ppid, s));
        }
    }
    names
}

/// Whether Turkish is the first language in the system settings.
#[allow(unsafe_code)]
pub fn system_is_turkish() -> bool {
    autoreleasepool(|_| {
        unsafe { NSLocale::preferredLanguages() }
            .first()
            .is_some_and(|language| language.to_string().starts_with("tr"))
    })
}

/// Program file and shown name of the running apps that have an icon in the Dock.
#[allow(unsafe_code)]
pub fn running_apps() -> Vec<(String, String)> {
    autoreleasepool(|_| unsafe {
        let own_pid = std::process::id() as i32;
        let mut apps: Vec<(String, String)> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| {
                app.activationPolicy() == NSApplicationActivationPolicy::Regular
                    && app.processIdentifier() != own_pid
            })
            .filter_map(|app| {
                let program = app.executableURL()?.lastPathComponent()?.to_string();
                let name = app.localizedName().map(|n| n.to_string());
                Some((program.clone(), name.unwrap_or(program)))
            })
            .filter(|(program, _)| program != "perdeon" && program != "Finder")
            .collect();
        apps.sort();
        apps.dedup();
        apps
    })
}

/// Reports honest macOS permission statuses (only requesting what is genuinely required).
pub fn check_permissions() -> Vec<NativePermissionInfo> {
    let ax_ok = is_accessibility_trusted();
    vec![
        NativePermissionInfo {
            name: "accessibility".to_string(),
            granted: ax_ok,
            required_for: vec!["strict_pointer_guard".to_string()],
            instructions: if permission_is_an_override() {
                "Optional, only for the strict pointer guard: System Settings -> Privacy & Security -> System & App Protection Override -> + -> Perdeon -> Override System Protections."
            } else {
                "Optional, only for the strict pointer guard: System Settings -> Privacy & Security -> Accessibility -> enable Perdeon."
            }
            .to_string(),
        },
        NativePermissionInfo {
            name: "display_control".to_string(),
            granted: true,
            required_for: vec![
                "display_discovery".to_string(),
                "display_layout".to_string(),
                "display_mirroring".to_string(),
                "poster_surface".to_string(),
                "menu_bar".to_string(),
                "pointer_confinement".to_string(),
            ],
            instructions: "Uses public CoreGraphics & AppKit APIs; Screen Recording permission is not required.".to_string(),
        },
    ]
}

// ---------------------------------------------------------------------------
// Native non-activating borderless AppKit NSPanel poster curtain host
// ---------------------------------------------------------------------------

/// Specification for a single macOS borderless non-activating `NSPanel` poster curtain.
#[derive(Debug, Clone)]
pub struct MacOsPosterSpec {
    pub output_name: String,
    pub rect: NativeRect,
    pub strict_above: bool,
    pub background_rgba: [u8; 4],
    pub rgba: Option<Arc<Vec<u8>>>,
}

// AppKit allocates and owns the destination. Never lend it a pointer into a dropped frame.
#[allow(unsafe_code)]
fn poster_image(spec: &MacOsPosterSpec, size: NSSize) -> Option<Retained<NSImage>> {
    let pixels = spec.rgba.as_ref()?;
    let (width, height) = (spec.rect.width as usize, spec.rect.height as usize);
    let row = width.checked_mul(4)?;
    if pixels.is_empty() || row.checked_mul(height)? != pixels.len() {
        return None;
    }
    // SAFETY: this is a single 8-bit RGBA plane owned by the retained representation.
    // Check both the stride and the actual allocation before copying the exact-length slice.
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), width as isize, height as isize,
            8, 4, true, false, NSDeviceRGBColorSpace, row as isize, 32)?;
        let dst = rep.bitmapData();
        if dst.is_null()
            || rep.bytesPerRow() != row as isize
            || rep.bytesPerPlane() < pixels.len() as isize
        {
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), dst, pixels.len());
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&rep);
        Some(image)
    }
}

/// The standard curtain lies just above the desktop icons. The strict one lies above all that belongs
/// to a session: windows, the Dock, the menu bar with its menus and notifications. Only the screen
/// saver, the lock screen and the pointer stay in front of it.
#[allow(unsafe_code)]
fn curtain_level(strict_above: bool) -> isize {
    let level = |key| unsafe { CGWindowLevelForKey(key) } as isize;
    if strict_above {
        level(K_CG_SCREEN_SAVER_WINDOW_LEVEL_KEY) - 1
    } else {
        level(K_CG_DESKTOP_ICON_WINDOW_LEVEL_KEY) + 1
    }
}

/// Manages borderless non-activating `NSPanel` poster surfaces across macOS Spaces on the main thread.
#[derive(Default)]
pub struct MacOsPosterHost {
    panels: HashMap<String, (Retained<NSPanel>, Retained<NSImageView>)>,
}

impl MacOsPosterHost {
    pub fn new() -> Self {
        Self {
            panels: HashMap::new(),
        }
    }

    pub fn active_outputs(&self) -> Vec<String> {
        let mut names: Vec<String> = self.panels.keys().cloned().collect();
        names.sort();
        names
    }

    #[allow(unsafe_code)]
    pub fn clear_all(&mut self) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        autoreleasepool(|_| {
            for (_, (panel, _)) in self.panels.drain() {
                panel.orderOut(None);
                panel.close();
            }
        });
    }

    #[allow(unsafe_code)]
    pub fn sync_targets(&mut self, specs: &[MacOsPosterSpec]) -> Result<(), String> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(
                "AppKit NSPanel poster surfaces require main-thread execution (start daemon via `perdeon daemon` / `run_macos_main_loop`)."
                    .to_string(),
            );
        };

        autoreleasepool(|_| {
            if self.panels.is_empty() {
                NSApplication::sharedApplication(mtm)
                    .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            }

            let target_names: Vec<&str> = specs.iter().map(|s| s.output_name.as_str()).collect();
            let stale: Vec<String> = self
                .panels
                .keys()
                .filter(|k| !target_names.contains(&k.as_str()))
                .cloned()
                .collect();
            for name in stale {
                if let Some((panel, _)) = self.panels.remove(&name) {
                    panel.orderOut(None);
                    panel.close();
                }
            }

            let primary_h = CGDisplay::main().bounds().size.height;
            for spec in specs {
                // CoreGraphics uses top-left origin while AppKit uses bottom-left relative to the primary display.
                let appkit_y = primary_h - f64::from(spec.rect.y) - f64::from(spec.rect.height);
                let frame = NSRect::new(
                    NSPoint::new(f64::from(spec.rect.x), appkit_y),
                    NSSize::new(f64::from(spec.rect.width), f64::from(spec.rect.height)),
                );

                let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
                let (panel, view) =
                    self.panels
                        .entry(spec.output_name.clone())
                        .or_insert_with(|| unsafe {
                            let p = NSPanel::initWithContentRect_styleMask_backing_defer(
                                mtm.alloc::<NSPanel>(),
                                frame,
                                style,
                                NSBackingStoreType::NSBackingStoreBuffered,
                                false,
                            );
                            p.setReleasedWhenClosed(false);
                            p.setOpaque(true);
                            p.setHasShadow(false);
                            p.setHidesOnDeactivate(false);
                            p.setIgnoresMouseEvents(false);
                            p.setCollectionBehavior(
                                NSWindowCollectionBehavior::CanJoinAllSpaces
                                    | NSWindowCollectionBehavior::Stationary
                                    | NSWindowCollectionBehavior::IgnoresCycle
                                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
                            );
                            let iv = NSImageView::initWithFrame(
                                mtm.alloc::<NSImageView>(),
                                NSRect::new(NSPoint::new(0.0, 0.0), frame.size),
                            );
                            iv.setImageScaling(NSImageScaling::NSImageScaleAxesIndependently);
                            p.setContentView(Some(&iv));
                            (p, iv)
                        });

                if panel.frame() != frame {
                    panel.setFrame_display(frame, true);
                }
                panel.setLevel(curtain_level(spec.strict_above));

                unsafe {
                    let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
                        f64::from(spec.background_rgba[0]) / 255.0,
                        f64::from(spec.background_rgba[1]) / 255.0,
                        f64::from(spec.background_rgba[2]) / 255.0,
                        1.0,
                    );
                    panel.setBackgroundColor(Some(&bg));

                    let image = poster_image(spec, frame.size);
                    view.setImage(image.as_deref());
                    panel.orderFrontRegardless();
                }
            }
        });

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Main-thread AppKit Event Loop, NSStatusItem Menu Bar & Native OS Observers
// ---------------------------------------------------------------------------

/// Name of a display for people, and whether it is the built-in panel, by display ID. Displays that
/// mirror another one are missing.
#[allow(unsafe_code)]
pub fn display_labels() -> Vec<(u32, String, bool)> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    autoreleasepool(|_| {
        NSScreen::screens(mtm)
            .iter()
            .filter_map(|screen| {
                let key = NSString::from_str("NSScreenNumber");
                let info = screen.deviceDescription();
                let number = info.get(&*key)?;
                // SAFETY: AppKit documents this entry as an NSNumber.
                let id: u32 = unsafe { msg_send![number, unsignedIntValue] };
                let name = unsafe { screen.localizedName() }.to_string();
                Some((id, name, CGDisplay::new(id).is_builtin()))
            })
            .collect()
    })
}

/// Brings the window of another Perdeon process to the front, if one is open.
#[allow(unsafe_code)]
pub fn activate_open_window() -> bool {
    let bundle = NSString::from_str("io.perdeon.app");
    let own_pid = std::process::id() as i32;
    autoreleasepool(|_| unsafe {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&bundle)
            .iter()
            .filter(|app| {
                app.processIdentifier() != own_pid
                    && app.activationPolicy() == NSApplicationActivationPolicy::Regular
            })
            .any(|app| {
                app.activateWithOptions(
                    NSApplicationActivationOptions::NSApplicationActivateAllWindows,
                )
            })
    })
}

enum MacOsMainCommand {
    SyncPosters(Vec<MacOsPosterSpec>),
    ClearPosters,
    UpdateMenu(NativeTrayState),
    SetPointerConfinement(Option<PointerOrder>),
    StopLoop,
}

struct MacOsSharedBridge {
    commands: Mutex<VecDeque<MacOsMainCommand>>,
    active_poster_outputs: Mutex<Vec<String>>,
    pointer_keeper: Mutex<Option<PointerKeeper>>,
    events_tx: Mutex<mpsc::Sender<NativeSessionEvent>>,
    loop_ended: AtomicBool,
}

/// How long `NSApplication` gets to end after the daemon has finished its work.
const MAIN_LOOP_STOP_LIMIT: Duration = Duration::from_secs(3);

impl MacOsSharedBridge {
    #[allow(unsafe_code)]
    fn push(&self, cmd: MacOsMainCommand) {
        if let Ok(mut q) = self.commands.lock() {
            // A busy main thread needs only the latest full frame. Never replay a stale
            // frame after a clear, or keep queuing images while a menu is open.
            if matches!(
                cmd,
                MacOsMainCommand::SyncPosters(_) | MacOsMainCommand::ClearPosters
            ) {
                q.retain(|pending| !matches!(pending, MacOsMainCommand::SyncPosters(_)));
            }
            q.push_back(cmd);
        }
        unsafe {
            dispatch_async_f(
                &_dispatch_main_q as *const c_void,
                std::ptr::null_mut(),
                drain_main_queue_commands,
            );
        }
    }

    /// Ends the main loop, called on the worker thread as its last step.
    ///
    /// `-[NSApplication stop:]` only affects a loop that is already running, so a quit during
    /// application launch would be lost. The request is repeated until the loop has ended. By now
    /// the displays are restored; a main thread that never answers must not keep the process alive.
    #[allow(unsafe_code)]
    fn stop_main_loop(&self, exit_code: c_int) {
        let started = Instant::now();
        while !self.loop_ended.load(Ordering::Acquire) {
            if started.elapsed() > MAIN_LOOP_STOP_LIMIT {
                eprintln!("perdeon: the macOS main loop did not end, exiting without it");
                unsafe { libc::_exit(exit_code) };
            }
            self.push(MacOsMainCommand::StopLoop);
            thread::park_timeout(Duration::from_millis(100));
        }
    }
}

static MAIN_BRIDGE: Mutex<Option<Arc<MacOsSharedBridge>>> = Mutex::new(None);

fn emit_macos_event(ev: NativeSessionEvent) {
    if let Ok(guard) = MAIN_BRIDGE.lock() {
        if let Some(bridge) = guard.as_ref() {
            if let Ok(tx) = bridge.events_tx.lock() {
                let _ = tx.send(ev);
            }
        }
    }
}

extern "C" fn display_reconfiguration_cb(
    _display: CGDirectDisplayID,
    flags: u32,
    _user_info: *mut c_void,
) {
    // Only signal after reconfiguration completes (skip the pre-change Begin notification).
    if (flags & K_CG_DISPLAY_BEGIN_CONFIGURATION_FLAG) == 0 {
        emit_macos_event(NativeSessionEvent::DisplayChanged);
    }
}

mod objc_observer {
    #![allow(unsafe_code)]
    use super::*;

    declare_class!(
        pub(super) struct PerdeonMacOsObserver;

        unsafe impl ClassType for PerdeonMacOsObserver {
            type Super = NSObject;
            type Mutability = mutability::InteriorMutable;
            const NAME: &'static str = "PerdeonMacOsObserver";
        }

        impl DeclaredClass for PerdeonMacOsObserver {
            type Ivars = ();
        }

        unsafe impl PerdeonMacOsObserver {
            #[method(onWillSleep:)]
            fn on_will_sleep(&self, _note: Option<&NSNotification>) {
                emit_macos_event(NativeSessionEvent::GoingToSleep);
            }

            #[method(onDidWake:)]
            fn on_did_wake(&self, _note: Option<&NSNotification>) {
                emit_macos_event(NativeSessionEvent::WokeUp);
            }

            #[method(onScreenLocked:)]
            fn on_screen_locked(&self, _note: Option<&NSNotification>) {
                emit_macos_event(NativeSessionEvent::ScreenLocked);
            }

            #[method(onScreenUnlocked:)]
            fn on_screen_unlocked(&self, _note: Option<&NSNotification>) {
                emit_macos_event(NativeSessionEvent::ScreenUnlocked);
            }

            #[method(onMenuPoster:)]
            fn on_menu_poster(&self, _sender: Option<&AnyObject>) {
                emit_macos_event(NativeSessionEvent::TrayAction(NativeTrayAction::SetPoster));
            }

            #[method(onMenuMirror:)]
            fn on_menu_mirror(&self, _sender: Option<&AnyObject>) {
                emit_macos_event(NativeSessionEvent::TrayAction(NativeTrayAction::SetMirror));
            }

            #[method(onMenuAuto:)]
            fn on_menu_auto(&self, _sender: Option<&AnyObject>) {
                emit_macos_event(NativeSessionEvent::TrayAction(NativeTrayAction::SetAuto));
            }

            #[method(onMenuSettings:)]
            fn on_menu_settings(&self, _sender: Option<&AnyObject>) {
                emit_macos_event(NativeSessionEvent::TrayAction(
                    NativeTrayAction::OpenSettings,
                ));
            }

            /// A click on the app icon while Perdeon already runs in the menu bar.
            #[method(applicationShouldHandleReopen:hasVisibleWindows:)]
            fn should_handle_reopen(&self, _app: &NSApplication, _has_windows: bool) -> bool {
                emit_macos_event(NativeSessionEvent::TrayAction(
                    NativeTrayAction::OpenSettings,
                ));
                false
            }

            #[method(onMenuQuit:)]
            fn on_menu_quit(&self, _sender: Option<&AnyObject>) {
                emit_macos_event(NativeSessionEvent::TrayAction(NativeTrayAction::Quit));
            }
        }
    );

    impl PerdeonMacOsObserver {
        pub(super) fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            unsafe { msg_send_id![super(this), init] }
        }
    }
}

use objc_observer::PerdeonMacOsObserver;

struct MainThreadUiState {
    poster_host: MacOsPosterHost,
    status_item: Retained<NSStatusItem>,
    item_poster: Retained<NSMenuItem>,
    item_mirror: Retained<NSMenuItem>,
    item_auto: Retained<NSMenuItem>,
    item_settings: Retained<NSMenuItem>,
    item_quit: Retained<NSMenuItem>,
    event_tap: Option<MainThreadEventTap>,
    follower: Option<PointerFollower>,
}

impl MainThreadUiState {
    /// Never uses both ways at once: they would pull the pointer against each other.
    fn keep_pointer(&mut self, order: Option<PointerOrder>) -> Option<PointerKeeper> {
        let strict = order.as_ref().is_some_and(|order| order.strict);
        if !strict {
            if let Some(tap) = self.event_tap.take() {
                tap.teardown();
            }
        } else if self.event_tap.is_none() {
            self.event_tap = MainThreadEventTap::install_on_main_runloop();
        }
        let tap_port_raw = self.event_tap.as_ref().map(|tap| tap.mach_port as usize);
        if let Ok(mut guard) = TAP_CONFINEMENT.lock() {
            *guard = order
                .as_ref()
                .zip(tap_port_raw)
                .map(|(order, tap_port_raw)| TapConfinementState {
                    active: true,
                    allowed: order.allowed.clone(),
                    fallback: order.fallback,
                    tap_port_raw,
                });
        }
        let Some(order) = order else {
            self.follower = None;
            return None;
        };
        if tap_port_raw.is_some() {
            self.follower = None;
            return Some(PointerKeeper::EventTap);
        }
        match &self.follower {
            Some(follower) => follower.set_area(order.allowed, order.fallback),
            None => match PointerFollower::start(order.allowed, order.fallback) {
                Ok(follower) => self.follower = Some(follower),
                Err(err) => {
                    eprintln!("perdeon: {err}");
                    return None;
                }
            },
        }
        Some(PointerKeeper::Follower)
    }

    #[allow(unsafe_code)]
    fn update_menu(&self, state: &NativeTrayState, mtm: MainThreadMarker) {
        let labels = tray_menu_labels(state.turkish);
        unsafe {
            self.item_poster
                .setTitle(&NSString::from_str(labels.poster));
            self.item_mirror
                .setTitle(&NSString::from_str(labels.mirror));
            self.item_auto.setTitle(&NSString::from_str(labels.auto));
            let settings = match state.update {
                Some(label) => format!("{} · {label}", labels.settings),
                None => labels.settings.to_owned(),
            };
            self.item_settings.setTitle(&NSString::from_str(&settings));
            self.item_quit.setTitle(&NSString::from_str(labels.quit));

            self.item_poster
                .setState(if state.is_poster && !state.is_auto {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            self.item_mirror
                .setState(if state.is_mirror && !state.is_auto {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            self.item_auto.setState(if state.is_auto {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });

            if let Some(btn) = self.status_item.button(mtm) {
                // Without the symbol the button keeps its title, "Perdeon".
                if let Some(symbol) = menu_bar_symbol(state.is_mirror, &state.tooltip) {
                    btn.setImage(Some(&symbol));
                    let marked = state.update.is_some();
                    btn.setTitle(&NSString::from_str(if marked { "•" } else { "" }));
                    btn.setImagePosition(if marked {
                        NSCellImagePosition::NSImageLeft
                    } else {
                        NSCellImagePosition::NSImageOnly
                    });
                }
                btn.setToolTip(Some(&NSString::from_str(&state.tooltip)));
            }
        }
    }
}

/// The Perdeon mark for the menu bar. The other screen is filled while the poster covers it and empty
/// while it shows the same as the main one. As a template macOS takes only the shape and colors it to
/// fit the menu bar, light or dark. Drawn by `packaging/macos/icon/build.sh`.
#[allow(unsafe_code)]
fn menu_bar_symbol(shared: bool, description: &str) -> Option<Retained<NSImage>> {
    let pdf: &[u8] = if shared {
        include_bytes!("../assets/menubar-shared.pdf")
    } else {
        include_bytes!("../assets/menubar-poster.pdf")
    };
    let symbol = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(pdf))?;
    unsafe {
        symbol.setTemplate(true);
        symbol.setAccessibilityDescription(Some(&NSString::from_str(description)));
    }
    Some(symbol)
}

thread_local! {
    static MAIN_UI: RefCell<Option<MainThreadUiState>> = const { RefCell::new(None) };
}

#[allow(unsafe_code)]
extern "C" fn drain_main_queue_commands(_ctx: *mut c_void) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let bridge = MAIN_BRIDGE.lock().ok().and_then(|g| g.clone());
    let Some(bridge) = bridge else {
        return;
    };

    let cmds: Vec<MacOsMainCommand> = bridge
        .commands
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default();

    let mut stop_requested = false;
    autoreleasepool(|_| {
        MAIN_UI.with(|cell| {
            let mut ui_opt = cell.borrow_mut();
            let Some(ui) = ui_opt.as_mut() else {
                for c in &cmds {
                    if matches!(c, MacOsMainCommand::StopLoop) {
                        stop_requested = true;
                    }
                }
                return;
            };

            for cmd in cmds {
                match cmd {
                    MacOsMainCommand::SyncPosters(specs) => {
                        let _ = ui.poster_host.sync_targets(&specs);
                        if let Ok(mut out) = bridge.active_poster_outputs.lock() {
                            *out = ui.poster_host.active_outputs();
                        }
                    }
                    MacOsMainCommand::ClearPosters => {
                        ui.poster_host.clear_all();
                        if let Ok(mut out) = bridge.active_poster_outputs.lock() {
                            out.clear();
                        }
                    }
                    MacOsMainCommand::UpdateMenu(state) => {
                        ui.update_menu(&state, mtm);
                    }
                    MacOsMainCommand::SetPointerConfinement(order) => {
                        let keeper = ui.keep_pointer(order);
                        if let Ok(mut current) = bridge.pointer_keeper.lock() {
                            *current = keeper;
                        }
                    }
                    MacOsMainCommand::StopLoop => {
                        stop_requested = true;
                    }
                }
            }
        });
    });

    if stop_requested {
        let app = NSApplication::sharedApplication(mtm);
        app.stop(None);
        // Post a dummy ApplicationDefined event so `NSApplication::run()` wakes up and returns
        // immediately instead of waiting for the next mouse/keyboard event.
        unsafe {
            if let Some(ev) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                NSEventType::ApplicationDefined,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags::empty(),
                0.0,
                0,
                None,
                0,
                0,
                0,
            ) {
                app.postEvent_atStart(&ev, true);
            }
        }
    }
}

/// Thread-safe handle held by the Tokio daemon thread to communicate with the macOS AppKit main
/// thread (`NSPanel` posters, `NSStatusItem` menu bar, `CGEventTap`, and native OS observers).
pub struct MacOsHostHandle {
    shared: Arc<MacOsSharedBridge>,
    events_rx: Mutex<mpsc::Receiver<NativeSessionEvent>>,
}

impl MacOsHostHandle {
    fn push(&self, cmd: MacOsMainCommand) {
        self.shared.push(cmd);
    }

    pub fn sync_posters(&self, specs: Vec<MacOsPosterSpec>) {
        self.push(MacOsMainCommand::SyncPosters(specs));
    }

    pub fn clear_posters(&self) {
        self.push(MacOsMainCommand::ClearPosters);
    }

    pub fn update_menu(&self, state: NativeTrayState) {
        self.push(MacOsMainCommand::UpdateMenu(state));
    }

    pub fn set_pointer_confinement(&self, order: Option<PointerOrder>) {
        self.push(MacOsMainCommand::SetPointerConfinement(order));
    }

    pub fn pointer_keeper(&self) -> Option<PointerKeeper> {
        self.shared.pointer_keeper.lock().ok().and_then(|g| *g)
    }

    pub fn active_poster_outputs(&self) -> Vec<String> {
        self.shared
            .active_poster_outputs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn drain_events(&self) -> Vec<NativeSessionEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.events_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    pub fn request_stop(&self) {
        self.push(MacOsMainCommand::StopLoop);
    }
}

/// Runs the native macOS AppKit `NSApplication` event loop (`Accessory` policy — no Dock icon)
/// on the OS main thread while `worker` executes the Tokio daemon on a dedicated background thread.
///
/// Wires:
/// - Borderless non-activating `NSPanel` poster curtains across Spaces
/// - Native `NSStatusItem` menu bar icon & controls (Poster / Mirror / Auto / Settings / Quit)
/// - `NSWorkspaceWillSleepNotification` / `NSWorkspaceDidWakeNotification`
/// - `NSDistributedNotificationCenter` `com.apple.screenIsLocked` / `com.apple.screenIsUnlocked`
/// - `CGDisplayRegisterReconfigurationCallback` display hotplug/reconfiguration notifications
/// - Pointer confinement: puts the pointer back, or holds it with a `CGEventTap` (when chosen and
///   Accessibility is granted)
#[allow(unsafe_code)]
pub fn run_macos_main_loop<F>(worker: F) -> Result<(), String>
where
    F: FnOnce(MacOsHostHandle) -> Result<(), String> + Send + 'static,
{
    let Some(mtm) = MainThreadMarker::new() else {
        return Err("run_macos_main_loop must be invoked on the macOS OS main thread".to_string());
    };

    let (ev_tx, ev_rx) = mpsc::channel::<NativeSessionEvent>();
    let shared = Arc::new(MacOsSharedBridge {
        commands: Mutex::new(VecDeque::new()),
        active_poster_outputs: Mutex::new(Vec::new()),
        pointer_keeper: Mutex::new(None),
        events_tx: Mutex::new(ev_tx),
        loop_ended: AtomicBool::new(false),
    });
    if let Ok(mut g) = MAIN_BRIDGE.lock() {
        *g = Some(shared.clone());
    }

    let handle = MacOsHostHandle {
        shared: shared.clone(),
        events_rx: Mutex::new(ev_rx),
    };
    let shared_for_stop = shared.clone();

    let (app, observer, ws_center, dist_center) = autoreleasepool(|_| unsafe {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let observer = PerdeonMacOsObserver::new();
        let obs_obj: &AnyObject = observer.as_ref();

        // The app icon starts no second process while this one runs from the same bundle: macOS
        // asks this one to show itself instead.
        let _: () = msg_send![&*app, setDelegate: obs_obj];

        // 1. Native sleep/wake notifications via NSWorkspace
        let ws = NSWorkspace::sharedWorkspace();
        let ws_center = ws.notificationCenter();
        ws_center.addObserver_selector_name_object(
            obs_obj,
            sel!(onWillSleep:),
            Some(NSWorkspaceWillSleepNotification),
            None,
        );
        ws_center.addObserver_selector_name_object(
            obs_obj,
            sel!(onDidWake:),
            Some(NSWorkspaceDidWakeNotification),
            None,
        );

        // 2. Native screen lock/unlock via NSDistributedNotificationCenter
        let dist_center = NSDistributedNotificationCenter::defaultCenter();
        let lock_name = NSString::from_str("com.apple.screenIsLocked");
        let unlock_name = NSString::from_str("com.apple.screenIsUnlocked");
        dist_center.addObserver_selector_name_object(
            obs_obj,
            sel!(onScreenLocked:),
            Some(&lock_name),
            None,
        );
        dist_center.addObserver_selector_name_object(
            obs_obj,
            sel!(onScreenUnlocked:),
            Some(&unlock_name),
            None,
        );

        // 3. Native CoreGraphics display reconfiguration / hotplug callback
        let _ = CGDisplayRegisterReconfigurationCallback(
            display_reconfiguration_cb,
            std::ptr::null_mut(),
        );

        // 4. Native NSStatusItem menu bar integration
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str("Perdeon"));
        let empty_key = NSString::from_str("");
        let labels = tray_menu_labels(false);

        let item_poster = NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(labels.poster),
            Some(sel!(onMenuPoster:)),
            &empty_key,
        );
        item_poster.setTarget(Some(obs_obj));

        let item_mirror = NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(labels.mirror),
            Some(sel!(onMenuMirror:)),
            &empty_key,
        );
        item_mirror.setTarget(Some(obs_obj));

        let item_auto = NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(labels.auto),
            Some(sel!(onMenuAuto:)),
            &empty_key,
        );
        item_auto.setTarget(Some(obs_obj));

        let item_settings = NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(labels.settings),
            Some(sel!(onMenuSettings:)),
            &empty_key,
        );
        item_settings.setTarget(Some(obs_obj));

        let item_quit = NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(labels.quit),
            Some(sel!(onMenuQuit:)),
            &empty_key,
        );
        item_quit.setTarget(Some(obs_obj));

        menu.addItem(&item_poster);
        menu.addItem(&item_mirror);
        menu.addItem(&item_auto);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&item_settings);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&item_quit);

        status_item.setMenu(Some(&menu));
        if let Some(btn) = status_item.button(mtm) {
            btn.setTitle(&NSString::from_str("Perdeon"));
            btn.setToolTip(Some(&NSString::from_str("Perdeon")));
        }

        let ui = MainThreadUiState {
            poster_host: MacOsPosterHost::new(),
            status_item,
            item_poster,
            item_mirror,
            item_auto,
            item_settings,
            item_quit,
            event_tap: None,
            follower: None,
        };
        ui.update_menu(&NativeTrayState::default(), mtm);
        MAIN_UI.with(|cell| {
            *cell.borrow_mut() = Some(ui);
        });

        (app, observer, ws_center, dist_center)
    });

    // Spawn the Tokio daemon on a dedicated worker thread; always wake & stop NSApplication when it finishes.
    let worker_join = thread::Builder::new()
        .name("perdeon-macos-daemon".into())
        .spawn(move || {
            let res = worker(handle);
            shared_for_stop.stop_main_loop(c_int::from(res.is_err()));
            res
        })
        .map_err(|e| format!("Failed to spawn macOS daemon worker thread: {e}"))?;

    // Enter AppKit's native main event loop until StopLoop is dispatched.
    unsafe {
        app.run();
    }
    shared.loop_ended.store(true, Ordering::Release);
    worker_join.thread().unpark();

    // Cleanly tear down ALL OS hooks, CGEventTap, NSPanels, and NSStatusItem on the main thread.
    autoreleasepool(|_| unsafe {
        let _ = CGDisplayRemoveReconfigurationCallback(
            display_reconfiguration_cb,
            std::ptr::null_mut(),
        );
        let obs_obj: &AnyObject = observer.as_ref();
        ws_center.removeObserver(obs_obj);
        dist_center.removeObserver(obs_obj);

        MAIN_UI.with(|cell| {
            if let Some(mut ui) = cell.borrow_mut().take() {
                ui.keep_pointer(None);
                ui.poster_host.clear_all();
                NSStatusBar::systemStatusBar().removeStatusItem(&ui.status_item);
            }
        });
    });

    if let Ok(mut g) = MAIN_BRIDGE.lock() {
        *g = None;
    }

    match worker_join.join() {
        Ok(res) => res,
        Err(_) => Err("macOS daemon worker thread panicked".to_string()),
    }
}

/// Ensures `CGDirectDisplayID` type alias stays referenced cleanly.
pub fn main_display_id() -> CGDirectDisplayID {
    CGDisplay::main().id
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use super::*;

    #[test]
    fn appkit_keeps_its_own_video_frame_and_rejects_bad_strides() {
        autoreleasepool(|_| {
            let mut spec = MacOsPosterSpec {
                output_name: "test".into(),
                rect: NativeRect {
                    x: 0,
                    y: 0,
                    width: 641,
                    height: 360,
                },
                strict_above: true,
                background_rgba: [0, 0, 0, 255],
                rgba: Some(Arc::new(vec![255; 641 * 360 * 4])),
            };
            let size = NSSize::new(641., 360.);
            let image = poster_image(&spec, size).expect("a full RGBA video frame");
            let original = spec.rgba.take().unwrap();
            assert_eq!(Arc::strong_count(&original), 1);
            drop(original);
            assert_eq!(unsafe { image.size() }, size);
            spec.rgba = Some(Arc::new(vec![0; 640 * 360 * 4]));
            assert!(poster_image(&spec, size).is_none());
            spec.rect.width = u32::MAX;
            spec.rect.height = u32::MAX;
            assert!(poster_image(&spec, size).is_none());
        });
    }

    #[test]
    fn the_menu_bar_symbols_are_templates_in_menu_bar_size() {
        for shared in [false, true] {
            let symbol = menu_bar_symbol(shared, "Perdeon").expect("a drawing AppKit can read");
            let size = unsafe { symbol.size() };
            assert!(unsafe { symbol.isTemplate() });
            assert_eq!((size.width, size.height), (22.0, 16.0));
        }
    }

    #[test]
    fn the_page_of_the_permission_depends_on_the_version() {
        for older in ["", "12.7.6", "26.4", "27.0", "27.2.1"] {
            assert!(!has_override_page(older), "{older}");
        }
        for newer in ["27.3", "27.3.1", "27.10", "28.0"] {
            assert!(has_override_page(newer), "{newer}");
        }
        assert!(!os_version().is_empty());
    }

    /// The keys are plain numbers here, so the system itself has to confirm their meaning.
    #[test]
    fn the_strict_curtain_covers_all_that_macos_shows_in_a_session() {
        const WALLPAPER: i32 = 2;
        const NORMAL_WINDOWS: i32 = 4;
        // Dock, menu bar, status items, modal panels, menus, dragging, overlays, help.
        const IN_FRONT_OF_WINDOWS: [i32; 8] = [7, 8, 9, 10, 11, 12, 15, 16];
        let level = |key| unsafe { CGWindowLevelForKey(key) } as isize;
        let icons = level(K_CG_DESKTOP_ICON_WINDOW_LEVEL_KEY);

        assert!(level(WALLPAPER) < icons);
        assert!(icons < curtain_level(false));
        assert!(curtain_level(false) < level(NORMAL_WINDOWS));
        for key in IN_FRONT_OF_WINDOWS {
            assert!(level(NORMAL_WINDOWS) < level(key), "key {key}");
            assert!(level(key) < curtain_level(true), "key {key}");
        }
        assert!(curtain_level(true) < level(K_CG_SCREEN_SAVER_WINDOW_LEVEL_KEY));
    }

    /// Pushes the pointer 20 points to the right every 8 ms, like a quick hand on a trackpad, against
    /// the middle of the main display, and prints how long it stays beyond and what that costs. Moves
    /// the real pointer for ten seconds and puts it back:
    /// `cargo test -p perdeon-native --release -- --ignored --nocapture pushed_pointer`
    #[test]
    #[ignore = "moves the pointer of whoever uses this Mac"]
    fn a_pushed_pointer_comes_back_within_milliseconds() {
        fn place() -> CGPoint {
            let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).unwrap();
            CGEvent::new(source).unwrap().location()
        }
        fn cpu_time() -> Duration {
            let mut spent = std::mem::MaybeUninit::<libc::rusage>::zeroed();
            let spent = unsafe {
                libc::getrusage(libc::RUSAGE_SELF, spent.as_mut_ptr());
                spent.assume_init()
            };
            [spent.ru_utime, spent.ru_stime]
                .map(|t| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000))
                .iter()
                .sum()
        }
        let start = place();
        let screen = display_bounds(&CGDisplay::main());
        let left = NativeRect {
            width: screen.width / 2,
            ..screen
        };
        let end = f64::from(left.width);
        let follower = PointerFollower::start(vec![left], left).unwrap();

        // Awake all the time, with nothing to do but look.
        let (began, before) = (Instant::now(), cpu_time());
        let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(end / 2.0, 300.0));
        while began.elapsed() < Duration::from_secs(4) {
            follower.shared.wake(|_| ());
            thread::sleep(Duration::from_millis(8));
        }
        let awake = (cpu_time() - before).as_secs_f64() / began.elapsed().as_secs_f64();
        thread::sleep(POINTER_CHECK_AFTER_MOVE * 2);
        let (began, before) = (Instant::now(), cpu_time());
        thread::sleep(Duration::from_secs(2));
        let asleep = (cpu_time() - before).as_secs_f64() / began.elapsed().as_secs_f64();

        let mut away = Vec::new();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(4) {
            let pushed = Instant::now();
            let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(end + 19.0, 300.0));
            follower.shared.wake(|_| ());
            while place().x >= end && pushed.elapsed() < Duration::from_millis(500) {
                thread::sleep(Duration::from_micros(200));
            }
            away.push(pushed.elapsed().as_secs_f64() * 1000.0);
            thread::sleep(Duration::from_millis(8).saturating_sub(pushed.elapsed()));
        }
        let stopping = Instant::now();
        drop(follower);
        let stopping = stopping.elapsed();
        let _ = CGDisplay::warp_mouse_cursor_position(start);

        away.sort_by(f64::total_cmp);
        let at = |part: f64| away[((away.len() - 1) as f64 * part) as usize];
        println!(
            "pushes {} | away ms: median {:.2}, 95% {:.2}, 99% {:.2}, longest {:.2} | \
             cpu: moving {:.2}%, resting {:.3}% | stopped in {stopping:?}",
            away.len(),
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.0),
            awake * 100.0,
            asleep * 100.0
        );
        assert!(at(0.99) < 20.0);
    }
}
