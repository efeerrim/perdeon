//! Cross-platform runtime detection, display queries, and OS backend dispatch.

use anyhow::Result;

use crate::core::backend::ScreensDisturbed;
#[cfg(not(target_os = "linux"))]
use crate::core::capabilities::build_capabilities_for;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use crate::core::capabilities::PermissionStatus;
#[cfg(target_os = "linux")]
use crate::core::capabilities::{
    build_capabilities_with_probe, classify_wayland_compositor, CapabilityProbe,
};
use crate::core::capabilities::{DisplayServerKind, PlatformCapabilities};
use crate::core::types::{LayoutPlan, ModeInfo, OutputInfo, OutputPlan, Rect, ScreenTopology};
use perdeon_native::placement::MirrorError;

#[cfg(target_os = "macos")]
pub mod macos_backend;
#[cfg(target_os = "linux")]
pub(crate) mod monitor;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "windows")]
pub mod windows_backend;

/// Detects the active graphical display server at runtime (never fakes XWayland as native Wayland).
pub fn detect_display_server() -> (DisplayServerKind, String, bool) {
    #[cfg(target_os = "windows")]
    {
        (
            DisplayServerKind::WindowsWin32,
            "Windows Desktop".to_string(),
            false,
        )
    }

    #[cfg(target_os = "macos")]
    {
        (
            DisplayServerKind::MacOsQuartz,
            "macOS Quartz / AppKit".to_string(),
            false,
        )
    }

    #[cfg(target_os = "linux")]
    {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".into());
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY")
            .filter(|v| !v.is_empty())
            .is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"));
        let has_display = std::env::var_os("DISPLAY")
            .filter(|v| !v.is_empty())
            .is_some();

        if has_wayland {
            let hypr = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
            let sway = std::env::var("SWAYSOCK").ok();
            let probe = wayland::probe_wayland_globals();
            let kind = classify_wayland_compositor(
                Some(&desktop),
                hypr.as_deref(),
                sway.as_deref(),
                probe.has_wlr_output_management,
            );
            return (kind, desktop, has_display);
        }

        if has_display {
            return (DisplayServerKind::LinuxX11, desktop, false);
        }

        (DisplayServerKind::Headless, desktop, false)
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        (DisplayServerKind::Headless, "unknown".to_string(), false)
    }
}

/// Queries live runtime platform capabilities and OS permissions without mutating display state.
pub fn runtime_capabilities() -> PlatformCapabilities {
    let (server, desktop, _has_xwayland) = detect_display_server();

    #[cfg(target_os = "linux")]
    {
        let mut probe = CapabilityProbe {
            is_xwayland: _has_xwayland,
            ..CapabilityProbe::default()
        };
        match server {
            DisplayServerKind::LinuxX11 => {
                probe.has_xfixes = x11rb::rust_connection::RustConnection::connect(None)
                    .map(|(c, _)| crate::x11::xfixes::supports_pointer_barriers(&c))
                    .unwrap_or(false);
            }
            DisplayServerKind::WaylandWlroots
            | DisplayServerKind::WaylandKwin
            | DisplayServerKind::WaylandMutter
            | DisplayServerKind::WaylandCinnamon
            | DisplayServerKind::WaylandGeneric => {
                let wl_probe = wayland::probe_wayland_globals();
                probe.has_layer_shell = wl_probe.has_layer_shell;
                probe.has_wlr_output_mgmt = wl_probe.has_wlr_output_management;
                probe.has_hyprland_ipc = wayland::compositors::hyprland_socket_path().is_some();
                probe.has_sway_ipc = std::env::var_os("SWAYSOCK")
                    .filter(|v| !v.is_empty())
                    .is_some();
                probe.has_kscreen_doctor = server == DisplayServerKind::WaylandKwin
                    && wayland::compositors::has_kscreen_doctor();
                probe.has_kscreen_mirror =
                    probe.has_kscreen_doctor && wayland::compositors::kscreen_doctor_can_mirror();
                probe.has_mutter_dbus = server == DisplayServerKind::WaylandMutter
                    && wayland::compositors::has_mutter_display_config();
                let extension = (server == DisplayServerKind::WaylandMutter)
                    .then(wayland::compositors::gnome_curtain_extension_version)
                    .flatten();
                probe.has_gnome_curtain_ext = extension.is_some();
                probe.outdated_gnome_curtain_ext =
                    extension.filter(|v| wayland::compositors::is_outdated_curtain_extension(v));
            }
            _ => {}
        }
        build_capabilities_with_probe(server, desktop, &probe, Vec::new())
    }

    #[cfg(target_os = "windows")]
    {
        let perms = perdeon_native::win32::check_permissions()
            .into_iter()
            .map(convert_perm)
            .collect();
        build_capabilities_for(server, desktop, false, false, false, false, perms)
    }

    #[cfg(target_os = "macos")]
    {
        let perms = perdeon_native::macos::check_permissions()
            .into_iter()
            .map(convert_perm)
            .collect();
        build_capabilities_for(server, desktop, false, false, false, false, perms)
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        build_capabilities_for(server, desktop, false, false, false, false, Vec::new())
    }
}

/// One-shot display topology discovery across all supported platforms.
pub fn query_monitors_platform() -> Result<ScreenTopology> {
    #[cfg(target_os = "linux")]
    {
        let (server, _, _) = detect_display_server();
        match server {
            DisplayServerKind::LinuxX11 => crate::x11::query_monitors_once(),
            DisplayServerKind::WaylandWlroots
            | DisplayServerKind::WaylandKwin
            | DisplayServerKind::WaylandMutter
            | DisplayServerKind::WaylandCinnamon
            | DisplayServerKind::WaylandGeneric => wayland::query_monitors_once(),
            _ => anyhow::bail!(
                "No graphical display server detected (neither DISPLAY nor WAYLAND_DISPLAY is set)."
            ),
        }
    }

    #[cfg(target_os = "windows")]
    {
        let displays = perdeon_native::win32::query_displays().map_err(|e| anyhow::anyhow!(e))?;
        Ok(topology_from_native_displays(displays))
    }

    #[cfg(target_os = "macos")]
    {
        let displays = perdeon_native::macos::query_displays().map_err(|e| anyhow::anyhow!(e))?;
        Ok(topology_from_native_displays(displays))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        anyhow::bail!("Unsupported operating system")
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn external_processes(entries: Vec<(u32, u32, String)>) -> Vec<String> {
    use crate::triggers::HelperPid;
    if !entries.is_empty() {
        HelperPid::prune(|pid| entries.iter().any(|entry| entry.0 == pid));
    }
    perdeon_native::external_programs(entries, HelperPid::marked)
}

/// Lists running user-owned process names across Linux, Windows, and macOS.
pub fn list_running_processes_platform() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        crate::triggers::list_running_user_processes()
    }
    #[cfg(target_os = "windows")]
    {
        external_processes(perdeon_native::win32::user_processes())
    }
    #[cfg(target_os = "macos")]
    {
        external_processes(perdeon_native::macos::user_processes())
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn convert_perm(p: perdeon_native::NativePermissionInfo) -> PermissionStatus {
    PermissionStatus {
        name: p.name,
        granted: p.granted,
        required_for: p.required_for,
        instructions: p.instructions,
    }
}

/// The error for the mode controller, which does not repeat a mirror that disturbed the screens.
pub fn mirror_failure(err: MirrorError) -> anyhow::Error {
    match err {
        MirrorError::Refused(reason) => anyhow::anyhow!(reason),
        MirrorError::Failed(reason) => ScreensDisturbed::mark(anyhow::anyhow!(reason)),
    }
}

/// Whether every output in `layout` is separate from those the plan wants it apart from. Outputs
/// that show the same picture in both, like a projector the user works with, do not matter.
pub fn has_plan_apart(layout: &ScreenTopology, plan: &LayoutPlan) -> bool {
    let planned = |name: &str| {
        let output = plan.outputs.iter().find(|o| o.name == name);
        output.map(|o| (o.x, o.y))
    };
    let shown: Vec<_> = layout
        .outputs
        .iter()
        .filter_map(|o| Some((o.geometry?, planned(&o.name))))
        .collect();
    shown.iter().enumerate().all(|(i, (area, place))| {
        let mut others = shown[i + 1..].iter();
        others.all(|(other, other_place)| !area.overlaps(*other) || place == other_place)
    })
}

/// Outputs of a mirror plan that show the primary's picture. Working displays are part of the plan
/// too, but keep their own place next to it.
pub fn mirror_targets(plan: &LayoutPlan) -> Vec<&OutputPlan> {
    let primary = plan
        .outputs
        .iter()
        .find(|o| o.output_id == plan.primary_output_id);
    plan.outputs
        .iter()
        .filter(|o| primary.is_some_and(|p| o.output_id != p.output_id && (o.x, o.y) == (p.x, p.y)))
        .collect()
}

/// Whether every mirrored output of the plan already shows the primary's picture.
pub fn is_already_mirrored(topology: &ScreenTopology, plan: &LayoutPlan) -> bool {
    let origin = |id: u32| {
        let output = topology.outputs.iter().find(|o| o.id == id)?;
        output.geometry.map(|g| (g.x, g.y))
    };
    let primary = origin(plan.primary_output_id);
    primary.is_some()
        && mirror_targets(plan)
            .iter()
            .all(|target| origin(target.output_id) == primary)
}

/// Active outputs that a mirror plan leaves alone, i.e. that must not be mirrored along with it.
pub fn working_outputs_beside_mirror(topology: &ScreenTopology, plan: &LayoutPlan) -> Vec<String> {
    let targets = mirror_targets(plan);
    topology
        .outputs
        .iter()
        .filter(|o| o.geometry.is_some() && o.id != plan.primary_output_id)
        .filter(|o| !targets.iter().any(|t| t.output_id == o.id))
        .map(|o| o.name.clone())
        .collect()
}

/// Describes where the live layout differs from a plan. Positions are compared relative to the
/// primary, because that is where Windows and macOS put the origin.
pub fn plan_deviations(topology: &ScreenTopology, plan: &LayoutPlan) -> Vec<String> {
    let (primary_x, primary_y) = plan
        .outputs
        .iter()
        .find(|o| o.output_id == plan.primary_output_id)
        .map_or((0, 0), |o| (o.x, o.y));
    plan.outputs
        .iter()
        .filter_map(|o| {
            let wanted = Rect::new(
                o.x.saturating_sub(primary_x),
                o.y.saturating_sub(primary_y),
                o.width,
                o.height,
            );
            let live = topology.outputs.iter().find(|out| out.name == o.name);
            match live.and_then(|out| out.geometry) {
                Some(rect) if rect == wanted => None,
                Some(rect) => Some(format!("{} is {rect} instead of {wanted}", o.name)),
                None => Some(format!("{} is off", o.name)),
            }
        })
        .collect()
}

#[allow(dead_code)]
pub fn topology_from_native_displays(
    displays: Vec<perdeon_native::NativeDisplay>,
) -> ScreenTopology {
    let mut max_r = 0i32;
    let mut max_b = 0i32;
    let mut outputs = Vec::with_capacity(displays.len());

    for d in displays {
        let geom = Rect::new(
            d.bounds.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            d.bounds.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            d.bounds.width.min(u32::from(u16::MAX)) as u16,
            d.bounds.height.min(u32::from(u16::MAX)) as u16,
        );
        max_r = max_r.max(geom.right());
        max_b = max_b.max(geom.bottom());
        let rotation = match d.rotation_degrees {
            90 => crate::core::types::ROTATION_90_BIT,
            180 => 4,
            270 => crate::core::types::ROTATION_270_BIT,
            _ => 1,
        };
        // Native bounds are already post-rotation; store unrotated dimensions in ModeInfo so
        // `effective_dimensions(mode.width, mode.height, rotation)` never double-rotates!
        let (mode_w, mode_h) = if d.rotation_degrees == 90 || d.rotation_degrees == 270 {
            (geom.height, geom.width)
        } else {
            (geom.width, geom.height)
        };
        let mode = ModeInfo {
            id: d.numeric_id,
            width: mode_w,
            height: mode_h,
            refresh_hz: d.refresh_hz,
        };
        outputs.push(OutputInfo {
            id: d.numeric_id,
            name: d.name,
            connected: d.connected,
            is_primary: d.is_primary,
            crtc: Some(d.numeric_id),
            geometry: Some(geom),
            current_mode: Some(mode.clone()),
            preferred_mode: Some(mode.clone()),
            available_modes: vec![mode],
            available_crtcs: vec![d.numeric_id],
            rotation,
            mm_width: 0,
            mm_height: 0,
        });
    }

    ScreenTopology {
        screen_width: max_r.clamp(0, i32::from(u16::MAX)) as u16,
        screen_height: max_b.clamp(0, i32::from(u16::MAX)) as u16,
        min_width: 320,
        max_width: 32768,
        min_height: 200,
        max_height: 32768,
        outputs,
    }
}
