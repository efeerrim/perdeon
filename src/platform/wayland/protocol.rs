//! Pure-Rust Wayland protocol implementations (`wayland-client` + `wayland-protocols-wlr`).
//!
//! Zero `unsafe` code:
//! - Registry global probing (`wl_compositor`, `wl_shm`, `wl_output`, `zwlr_output_manager_v1`,
//!   `zwlr_layer_shell_v1`, `zxdg_output_manager_v1`).
//! - Native output discovery & layout configuration via `zwlr_output_management_v1` (wlroots /
//!   Sway / Hyprland / River / Niri / labwc).
//! - Fallback pure `wl_output` v4 discovery when `zwlr_output_management_v1` is absent.
//! - Native per-output curtain surfaces via `zwlr_layer_shell_v1` + `wl_shm` backed by private
//!   unlinked files in `$XDG_RUNTIME_DIR` (`tmpfs`) passed via `AsFd` (no raw `mmap` needed).

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use tracing::debug;
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};

use crate::config::{PosterConfig, ProtectionMode, WindowMode};
use crate::core::types::{
    LayoutPlan, ModeInfo, OutputInfo, Rect, ScreenTopology, ROTATION_270_BIT, ROTATION_90_BIT,
};
use crate::platform::wayland::compositors::{planned_mode, planned_scale};
use crate::poster::{ArtworkSignature, ComposedPoster};

static SHM_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Globals advertised by the active Wayland compositor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WaylandGlobalProbe {
    pub connected: bool,
    pub has_compositor: bool,
    pub has_shm: bool,
    pub has_wlr_output_management: bool,
    pub wlr_output_management_version: u32,
    pub has_layer_shell: bool,
    pub layer_shell_version: u32,
    pub has_xdg_output: bool,
    pub wl_output_count: usize,
}

struct ProbeState {
    probe: WaylandGlobalProbe,
}

impl Dispatch<wl_registry::WlRegistry, ()> for ProbeState {
    fn event(
        state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            interface, version, ..
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => state.probe.has_compositor = true,
                "wl_shm" => state.probe.has_shm = true,
                "wl_output" => state.probe.wl_output_count += 1,
                "zwlr_output_manager_v1" => {
                    state.probe.has_wlr_output_management = true;
                    state.probe.wlr_output_management_version = version;
                }
                "zwlr_layer_shell_v1" => {
                    state.probe.has_layer_shell = true;
                    state.probe.layer_shell_version = version;
                }
                "zxdg_output_manager_v1" => state.probe.has_xdg_output = true,
                _ => {}
            }
        }
    }
}

/// Connects to `$WAYLAND_DISPLAY` and probes advertised Wayland globals without side effects.
pub fn probe_wayland_globals() -> WaylandGlobalProbe {
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(_) => return WaylandGlobalProbe::default(),
    };
    let mut queue = conn.new_event_queue::<ProbeState>();
    let qh = queue.handle();
    let display = conn.display();
    let _registry = display.get_registry(&qh, ());
    let mut state = ProbeState {
        probe: WaylandGlobalProbe {
            connected: true,
            ..WaylandGlobalProbe::default()
        },
    };
    if queue.roundtrip(&mut state).is_err() {
        return WaylandGlobalProbe::default();
    }
    state.probe
}

/// Pure representation of a `zwlr_output_mode_v1` mode.
#[derive(Debug, Clone, PartialEq)]
pub struct WlrModeSnapshot {
    pub id: u32,
    pub width: i32,
    pub height: i32,
    pub refresh_mhz: i32,
    pub preferred: bool,
}

/// Pure representation of a `zwlr_output_head_v1` output head.
#[derive(Debug, Clone, PartialEq)]
pub struct WlrHeadSnapshot {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub x: i32,
    pub y: i32,
    pub transform: u16,
    pub scale: f64,
    pub mm_width: u32,
    pub mm_height: u32,
    pub current_mode_id: Option<u32>,
    pub modes: Vec<WlrModeSnapshot>,
}

/// Pure representation of a `wl_output` v4 global.
#[derive(Debug, Clone, PartialEq)]
pub struct WlOutputSnapshot {
    pub global_name: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub refresh_mhz: i32,
    pub mm_width: u32,
    pub mm_height: u32,
    pub transform: u16,
    pub scale: i32,
}

/// Maps a Wayland `wl_output::Transform` discriminant to RandR-compatible rotation bitmask.
pub fn wayland_transform_to_rotation_mask(transform: i32) -> u16 {
    match transform {
        1 | 5 => ROTATION_90_BIT,  // 90 / Flipped90
        2 | 6 => 4,                // 180 / Flipped180
        3 | 7 => ROTATION_270_BIT, // 270 / Flipped270
        _ => 1,                    // Normal / Flipped
    }
}

/// Maps RandR-compatible rotation bitmask back to Wayland `wl_output::Transform`.
pub fn rotation_mask_to_wayland_transform(rotation: u16) -> wl_output::Transform {
    if rotation & ROTATION_90_BIT != 0 {
        wl_output::Transform::_90
    } else if rotation & 4 != 0 {
        wl_output::Transform::_180
    } else if rotation & ROTATION_270_BIT != 0 {
        wl_output::Transform::_270
    } else {
        wl_output::Transform::Normal
    }
}

/// Matches a desired `(width, height, refresh_hz)` against a head's `zwlr_output_mode_v1` list.
/// Essential because Wayland `protocol_id`s are connection-local and cannot be reused across
/// separate `Connection::connect_to_env()` calls.
pub fn match_wlr_mode_id(
    modes: &[WlrModeSnapshot],
    width: u16,
    height: u16,
    refresh_hz: f64,
) -> Option<u32> {
    let target_w = i32::from(width);
    let target_h = i32::from(height);
    let target_mhz = (refresh_hz * 1000.0).round() as i32;
    modes
        .iter()
        .filter(|m| m.width == target_w && m.height == target_h)
        .min_by_key(|m| (m.refresh_mhz - target_mhz).abs())
        .map(|m| m.id)
}

fn logical_dim(physical: u16, scale: f64) -> u16 {
    let s = if scale.is_finite() && scale > 0.1 {
        scale
    } else {
        1.0
    };
    ((f64::from(physical) / s).round() as u32).clamp(1, u32::from(u16::MAX)) as u16
}

/// Converts pure `zwlr_output_head_v1` snapshots into a platform-independent `ScreenTopology`.
pub fn convert_wlr_heads_to_topology(heads: &[WlrHeadSnapshot]) -> ScreenTopology {
    let mut outputs = Vec::with_capacity(heads.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;

    // Wayland has no global "primary" bit in wlr-output-management; prefer head at (0,0),
    // otherwise the first enabled head.
    let primary_idx = heads
        .iter()
        .position(|h| h.enabled && h.x == 0 && h.y == 0)
        .or_else(|| heads.iter().position(|h| h.enabled));

    for (idx, h) in heads.iter().enumerate() {
        let modes: Vec<ModeInfo> = h
            .modes
            .iter()
            .filter(|m| m.width > 0 && m.height > 0)
            .map(|m| ModeInfo {
                id: m.id,
                width: m.width.min(i32::from(u16::MAX)) as u16,
                height: m.height.min(i32::from(u16::MAX)) as u16,
                refresh_hz: (m.refresh_mhz.max(0) as f64) / 1000.0,
            })
            .collect();

        let current_mode = h
            .current_mode_id
            .and_then(|cid| modes.iter().find(|m| m.id == cid).cloned())
            .or_else(|| {
                if h.enabled {
                    modes.first().cloned()
                } else {
                    None
                }
            });
        let preferred_mode = h
            .modes
            .iter()
            .find(|m| m.preferred)
            .and_then(|pm| modes.iter().find(|m| m.id == pm.id).cloned())
            .or_else(|| modes.first().cloned());

        let geometry = if h.enabled {
            current_mode.as_ref().map(|cm| {
                let (ew, eh) =
                    crate::core::types::effective_dimensions(cm.width, cm.height, h.transform);
                let lw = logical_dim(ew, h.scale);
                let lh = logical_dim(eh, h.scale);
                let rect = Rect::new(
                    h.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    h.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    lw,
                    lh,
                );
                max_r = max_r.max(rect.right());
                max_b = max_b.max(rect.bottom());
                rect
            })
        } else {
            None
        };

        outputs.push(OutputInfo {
            id: h.id,
            name: if h.name.is_empty() {
                format!("WL-{}", h.id)
            } else {
                h.name.clone()
            },
            connected: true,
            is_primary: primary_idx == Some(idx),
            crtc: if h.enabled { Some(h.id) } else { None },
            geometry,
            current_mode,
            preferred_mode,
            available_modes: modes,
            available_crtcs: vec![h.id],
            rotation: h.transform,
            mm_width: h.mm_width,
            mm_height: h.mm_height,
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

/// Converts pure `wl_output` v4 snapshots into `ScreenTopology`.
pub fn convert_wl_outputs_to_topology(snaps: &[WlOutputSnapshot]) -> ScreenTopology {
    let mut outputs = Vec::with_capacity(snaps.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;
    let primary_idx = snaps
        .iter()
        .position(|s| s.x == 0 && s.y == 0)
        .or(if snaps.is_empty() { None } else { Some(0) });

    for (idx, s) in snaps.iter().enumerate() {
        let w = s.width.max(0).min(i32::from(u16::MAX)) as u16;
        let h = s.height.max(0).min(i32::from(u16::MAX)) as u16;
        let scale = f64::from(s.scale.max(1));
        let mode = (w > 0 && h > 0).then_some(ModeInfo {
            id: s.global_name,
            width: w,
            height: h,
            refresh_hz: (s.refresh_mhz.max(0) as f64) / 1000.0,
        });
        let geometry = mode.as_ref().map(|cm| {
            let (ew, eh) =
                crate::core::types::effective_dimensions(cm.width, cm.height, s.transform);
            let lw = logical_dim(ew, scale);
            let lh = logical_dim(eh, scale);
            let rect = Rect::new(
                s.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                s.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                lw,
                lh,
            );
            max_r = max_r.max(rect.right());
            max_b = max_b.max(rect.bottom());
            rect
        });

        outputs.push(OutputInfo {
            id: s.global_name,
            name: if s.name.is_empty() {
                format!("WL-{}", s.global_name)
            } else {
                s.name.clone()
            },
            connected: true,
            is_primary: primary_idx == Some(idx),
            crtc: Some(s.global_name),
            geometry,
            current_mode: mode.clone(),
            preferred_mode: mode.clone(),
            available_modes: mode.into_iter().collect(),
            available_crtcs: vec![s.global_name],
            rotation: s.transform,
            mm_width: s.mm_width,
            mm_height: s.mm_height,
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

// ---------------------------------------------------------------------------
// Real `zwlr_output_management_v1` client (query + apply)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum WlrConfigOutcome {
    Succeeded,
    Failed(String),
    Cancelled,
}

struct WlrQueryState {
    manager: Option<ZwlrOutputManagerV1>,
    serial: u32,
    done: bool,
    heads: HashMap<u32, (ZwlrOutputHeadV1, WlrHeadSnapshot)>,
    mode_owners: HashMap<u32, u32>,
    mode_proxies: HashMap<u32, ZwlrOutputModeV1>,
    config_outcome: Option<WlrConfigOutcome>,
}

impl WlrQueryState {
    fn new() -> Self {
        Self {
            manager: None,
            serial: 0,
            done: false,
            heads: HashMap::new(),
            mode_owners: HashMap::new(),
            mode_proxies: HashMap::new(),
            config_outcome: None,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WlrQueryState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "zwlr_output_manager_v1" {
                let bound =
                    registry.bind::<ZwlrOutputManagerV1, _, _>(name, version.min(4), qh, ());
                state.manager = Some(bound);
            }
        }
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for WlrQueryState {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                let id = head.id().protocol_id();
                state.heads.insert(
                    id,
                    (
                        head,
                        WlrHeadSnapshot {
                            id,
                            name: String::new(),
                            description: String::new(),
                            enabled: false,
                            x: 0,
                            y: 0,
                            transform: 1,
                            scale: 1.0,
                            mm_width: 0,
                            mm_height: 0,
                            current_mode_id: None,
                            modes: Vec::new(),
                        },
                    ),
                );
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                state.serial = serial;
                state.done = true;
            }
            zwlr_output_manager_v1::Event::Finished => {
                state.done = true;
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(WlrQueryState, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for WlrQueryState {
    fn event(
        state: &mut Self,
        head: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let head_id = head.id().protocol_id();
        if let zwlr_output_head_v1::Event::Mode { mode } = event {
            let mode_id = mode.id().protocol_id();
            state.mode_owners.insert(mode_id, head_id);
            state.mode_proxies.insert(mode_id, mode);
            if let Some((_, snap)) = state.heads.get_mut(&head_id) {
                snap.modes.push(WlrModeSnapshot {
                    id: mode_id,
                    width: 0,
                    height: 0,
                    refresh_mhz: 0,
                    preferred: false,
                });
            }
            return;
        }

        let Some((_, snap)) = state.heads.get_mut(&head_id) else {
            return;
        };
        match event {
            zwlr_output_head_v1::Event::Name { name } => snap.name = name,
            zwlr_output_head_v1::Event::Description { description } => {
                snap.description = description
            }
            zwlr_output_head_v1::Event::PhysicalSize { width, height } => {
                snap.mm_width = width.max(0) as u32;
                snap.mm_height = height.max(0) as u32;
            }
            zwlr_output_head_v1::Event::Enabled { enabled } => snap.enabled = enabled != 0,
            zwlr_output_head_v1::Event::CurrentMode { mode } => {
                snap.current_mode_id = Some(mode.id().protocol_id());
            }
            zwlr_output_head_v1::Event::Position { x, y } => {
                snap.x = x;
                snap.y = y;
            }
            zwlr_output_head_v1::Event::Transform { transform } => {
                let raw = match transform {
                    WEnum::Value(t) => t as i32,
                    WEnum::Unknown(v) => v as i32,
                };
                snap.transform = wayland_transform_to_rotation_mask(raw);
            }
            zwlr_output_head_v1::Event::Scale { scale } => snap.scale = scale,
            zwlr_output_head_v1::Event::Finished => {
                state.heads.remove(&head_id);
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(WlrQueryState, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for WlrQueryState {
    fn event(
        state: &mut Self,
        mode: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let mode_id = mode.id().protocol_id();
        let Some(&head_id) = state.mode_owners.get(&mode_id) else {
            return;
        };
        let Some((_, snap)) = state.heads.get_mut(&head_id) else {
            return;
        };
        let Some(entry) = snap.modes.iter_mut().find(|m| m.id == mode_id) else {
            return;
        };
        match event {
            zwlr_output_mode_v1::Event::Size { width, height } => {
                entry.width = width;
                entry.height = height;
            }
            zwlr_output_mode_v1::Event::Refresh { refresh } => {
                entry.refresh_mhz = refresh;
            }
            zwlr_output_mode_v1::Event::Preferred => {
                entry.preferred = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for WlrQueryState {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_configuration_v1::Event::Succeeded => {
                state.config_outcome = Some(WlrConfigOutcome::Succeeded);
            }
            zwlr_output_configuration_v1::Event::Failed => {
                state.config_outcome = Some(WlrConfigOutcome::Failed(
                    "Compositor rejected output configuration".to_string(),
                ));
            }
            zwlr_output_configuration_v1::Event::Cancelled => {
                state.config_outcome = Some(WlrConfigOutcome::Cancelled);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for WlrQueryState {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrOutputConfigurationHeadV1,
        _event: zwlr_output_configuration_head_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

fn collect_wlr_state(conn: &Connection) -> Result<(EventQueue<WlrQueryState>, WlrQueryState)> {
    let mut queue = conn.new_event_queue::<WlrQueryState>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = WlrQueryState::new();
    queue
        .roundtrip(&mut state)
        .context("Wayland registry roundtrip failed")?;
    if state.manager.is_none() {
        bail!("Compositor does not advertise zwlr_output_manager_v1");
    }
    // Second roundtrip flushes head/mode properties and `done`.
    queue
        .roundtrip(&mut state)
        .context("zwlr_output_manager_v1 initial state roundtrip failed")?;
    if !state.done {
        let _ = queue.roundtrip(&mut state);
    }
    Ok((queue, state))
}

/// Queries live Wayland display topology using `zwlr_output_management_v1`.
pub fn query_wlr_topology() -> Result<ScreenTopology> {
    let conn = Connection::connect_to_env().context("Could not connect to Wayland compositor")?;
    let (_queue, state) = collect_wlr_state(&conn)?;
    let mut heads: Vec<WlrHeadSnapshot> = state.heads.into_values().map(|(_, s)| s).collect();
    heads.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(convert_wlr_heads_to_topology(&heads))
}

/// Applies an extended multi-display `LayoutPlan` via `zwlr_output_management_v1`.
///
/// Matches modes across connections by `(width, height, refresh_mhz)` (never stale protocol IDs),
/// checks all position pairs for mirror overlap, and retries up to 3 times if the compositor returns
/// `Cancelled` due to a concurrent serial update.
pub fn apply_wlr_layout(topology: &ScreenTopology, plan: &LayoutPlan) -> Result<bool> {
    // Detect whether plan is requesting overlapping clone/mirror positions (which wlr-output-management
    // cannot represent natively). Check ALL pairs, not just adjacent pairs!
    for i in 0..plan.outputs.len() {
        for j in (i + 1)..plan.outputs.len() {
            if plan.outputs[i].x == plan.outputs[j].x && plan.outputs[i].y == plan.outputs[j].y {
                bail!(
                    "zwlr_output_management_v1 does not define hardware output mirroring across all wlroots compositors"
                );
            }
        }
    }

    configure_wlr_heads(topology, plan, &[])
}

/// Applies the plan as it is, overlapping outputs included. `switch_off` names outputs that have to
/// be disabled.
pub fn configure_wlr_heads(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    switch_off: &[String],
) -> Result<bool> {
    const MAX_ATTEMPTS: usize = 3;
    for attempt in 0..MAX_ATTEMPTS {
        let conn =
            Connection::connect_to_env().context("Could not connect to Wayland compositor")?;
        let (mut queue, mut state) = collect_wlr_state(&conn)?;

        // Idempotent short-circuit if every planned output already has the target position, mode,
        // rotation and scale.
        let mut already_satisfied = !state
            .heads
            .values()
            .any(|(_, s)| s.enabled && switch_off.contains(&s.name));
        for target in &plan.outputs {
            let Some((_, snap)) = state.heads.values().find(|(_, s)| s.name == target.name) else {
                bail!("The compositor does not report the output {}", target.name);
            };
            let mode_matches = match planned_mode(topology, target) {
                Some(dm) => {
                    let target_wlr_id =
                        match_wlr_mode_id(&snap.modes, dm.width, dm.height, dm.refresh_hz);
                    target_wlr_id.is_none() || snap.current_mode_id == target_wlr_id
                }
                None => true,
            };
            if !snap.enabled
                || snap.x != i32::from(target.x)
                || snap.y != i32::from(target.y)
                || snap.transform != target.rotation
                || (planned_scale(topology, target, snap.scale) - snap.scale).abs() >= 0.01
                || !mode_matches
            {
                already_satisfied = false;
                break;
            }
        }
        if already_satisfied {
            return Ok(false);
        }

        let qh = queue.handle();
        let manager = state
            .manager
            .as_ref()
            .ok_or_else(|| anyhow!("zwlr_output_manager_v1 missing"))?
            .clone();

        let config = manager.create_configuration(state.serial, &qh, ());
        for (head, snap) in state.heads.values() {
            if let Some(target) = plan.outputs.iter().find(|o| o.name == snap.name) {
                let cfg_head = config.enable_head(head, &qh, ());
                // Match mode by physical dimensions + refresh rate on THIS connection (never by
                // protocol_id from an earlier connection).
                if let Some(dm) = planned_mode(topology, target) {
                    if let Some(local_mode_id) =
                        match_wlr_mode_id(&snap.modes, dm.width, dm.height, dm.refresh_hz)
                    {
                        if let Some(mode_proxy) = state.mode_proxies.get(&local_mode_id) {
                            cfg_head.set_mode(mode_proxy);
                        }
                    }
                }
                cfg_head.set_position(i32::from(target.x), i32::from(target.y));
                // The compositor keeps what is not set, so a flipped output stays flipped.
                if !snap.enabled || snap.transform != target.rotation {
                    cfg_head.set_transform(rotation_mask_to_wayland_transform(target.rotation));
                }
                cfg_head.set_scale(planned_scale(topology, target, snap.scale));
            } else if snap.enabled && !switch_off.contains(&snap.name) {
                let cfg_head = config.enable_head(head, &qh, ());
                cfg_head.set_position(snap.x, snap.y);
                if snap.scale.is_finite() && snap.scale > 0.1 {
                    cfg_head.set_scale(snap.scale);
                }
            } else {
                config.disable_head(head);
            }
        }

        config.apply();
        conn.flush()
            .context("Failed to flush zwlr_output_configuration_v1")?;

        for _ in 0..8 {
            if state.config_outcome.is_some() {
                break;
            }
            queue
                .blocking_dispatch(&mut state)
                .context("zwlr_output_configuration_v1 dispatch failed")?;
        }
        config.destroy();
        let _ = conn.flush();

        match state.config_outcome {
            Some(WlrConfigOutcome::Succeeded) => return Ok(true),
            Some(WlrConfigOutcome::Failed(msg)) => bail!("{msg}"),
            Some(WlrConfigOutcome::Cancelled) if attempt + 1 < MAX_ATTEMPTS => {
                debug!(
                    attempt = attempt + 1,
                    "zwlr_output_configuration_v1 cancelled by concurrent change; retrying with fresh serial"
                );
                continue;
            }
            Some(WlrConfigOutcome::Cancelled) => {
                bail!("Output configuration cancelled due to concurrent topology changes after {MAX_ATTEMPTS} attempts");
            }
            None => bail!("zwlr_output_configuration_v1 did not emit succeeded/failed"),
        }
    }

    bail!("zwlr_output_configuration_v1 failed after retries")
}

// ---------------------------------------------------------------------------
// Pure `wl_output` v4 fallback discovery
// ---------------------------------------------------------------------------

struct WlOutputState {
    outputs: HashMap<u32, (wl_output::WlOutput, WlOutputSnapshot)>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WlOutputState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            if interface == "wl_output" {
                let proxy =
                    registry.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, name);
                state.outputs.insert(
                    name,
                    (
                        proxy,
                        WlOutputSnapshot {
                            global_name: name,
                            name: String::new(),
                            x: 0,
                            y: 0,
                            width: 0,
                            height: 0,
                            refresh_mhz: 0,
                            mm_width: 0,
                            mm_height: 0,
                            transform: 1,
                            scale: 1,
                        },
                    ),
                );
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for WlOutputState {
    fn event(
        state: &mut Self,
        _proxy: &wl_output::WlOutput,
        event: wl_output::Event,
        global_name: &u32,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let Some((_, snap)) = state.outputs.get_mut(global_name) else {
            return;
        };
        match event {
            wl_output::Event::Geometry {
                x,
                y,
                physical_width,
                physical_height,
                transform,
                ..
            } => {
                snap.x = x;
                snap.y = y;
                snap.mm_width = physical_width.max(0) as u32;
                snap.mm_height = physical_height.max(0) as u32;
                let raw = match transform {
                    WEnum::Value(t) => t as i32,
                    WEnum::Unknown(v) => v as i32,
                };
                snap.transform = wayland_transform_to_rotation_mask(raw);
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                refresh,
            } => {
                let is_current = match flags {
                    WEnum::Value(f) => f.contains(wl_output::Mode::Current),
                    WEnum::Unknown(_) => false,
                };
                if is_current || snap.width == 0 {
                    snap.width = width;
                    snap.height = height;
                    snap.refresh_mhz = refresh;
                }
            }
            wl_output::Event::Scale { factor } => snap.scale = factor,
            wl_output::Event::Name { name } => snap.name = name,
            _ => {}
        }
    }
}

/// Queries connected outputs using core Wayland `wl_output` v4 globals.
pub fn query_wl_output_topology() -> Result<ScreenTopology> {
    let conn = Connection::connect_to_env().context("Could not connect to Wayland compositor")?;
    let mut queue = conn.new_event_queue::<WlOutputState>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = WlOutputState {
        outputs: HashMap::new(),
    };
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;
    let mut snaps: Vec<WlOutputSnapshot> = state.outputs.into_values().map(|(_, s)| s).collect();
    snaps.sort_by_key(|s| s.global_name);
    Ok(convert_wl_outputs_to_topology(&snaps))
}

// ---------------------------------------------------------------------------
// Native `zwlr_layer_shell_v1` + `wl_shm` curtain surface manager
// ---------------------------------------------------------------------------

/// Packs an RGBA8888 buffer into little-endian ARGB8888 (`wl_shm::Format::Argb8888` / `Xrgb8888`).
pub fn pack_rgba_to_wayland_argb8888(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        // Little-endian ARGB8888 is B, G, R, A in memory.
        out.push(px[2]);
        out.push(px[1]);
        out.push(px[0]);
        out.push(px[3]);
    }
    out
}

/// Maps `ProtectionMode` + `WindowMode` to the appropriate `zwlr_layer_shell_v1` layer.
pub fn select_layer_for_protection(protection: ProtectionMode, window_mode: WindowMode) -> Layer {
    match (protection, window_mode) {
        // Panels and notifications live in the top layer.
        (ProtectionMode::Strict, _) => Layer::Overlay,
        (ProtectionMode::Standard, WindowMode::Override) => Layer::Overlay,
        (ProtectionMode::Standard, WindowMode::StrictAbove) => Layer::Top,
        (ProtectionMode::Standard, WindowMode::Desktop) => Layer::Background,
        (ProtectionMode::Standard, WindowMode::EwmhBelow) => Layer::Bottom,
    }
}

struct ShmFrame {
    buffer: wl_buffer::WlBuffer,
    pool: wl_shm_pool::WlShmPool,
    file: File,
    size: (u32, u32),
}

impl Drop for ShmFrame {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

struct ActiveLayerSurface {
    output_name: String,
    surface: wl_surface::WlSurface,
    layer_surface: ZwlrLayerSurfaceV1,
    buffer: Option<ShmFrame>,
    spare: Option<ShmFrame>,
    /// Whether the compositor has handed `buffer` back already. Many do so right after the commit.
    released: bool,
    retired: Vec<ShmFrame>,
    configured_width: u32,
    configured_height: u32,
    configured: bool,
    closed: bool,
    layer: Layer,
    painted: Option<Painted>,
}

/// What the last committed buffer of a surface shows.
#[derive(Debug, PartialEq)]
struct Painted {
    width: u32,
    height: u32,
    background: [u8; 4],
    /// Signature and size of the composition, `None` for the plain background colour.
    artwork: Option<(ArtworkSignature, u32, u32, Option<u64>)>,
}

impl Painted {
    fn animated(&self) -> bool {
        matches!(&self.artwork, Some((_, _, _, Some(_))))
    }
}

impl ActiveLayerSurface {
    /// Whether the compositor still shows this surface with content.
    fn is_visible(&self) -> bool {
        !self.closed && self.painted.is_some()
    }

    fn destroy(self) {
        self.layer_surface.destroy();
        self.surface.destroy();
    }
}

struct LayerShellState {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    /// `global_name -> (proxy, output_name, integer_scale)`
    outputs: HashMap<u32, (wl_output::WlOutput, String, i32)>,
    surfaces: HashMap<String, ActiveLayerSurface>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for LayerShellState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_compositor" => {
                    state.compositor = Some(registry.bind::<wl_compositor::WlCompositor, _, _>(
                        name,
                        version.min(5),
                        qh,
                        (),
                    ));
                }
                "wl_shm" => {
                    state.shm =
                        Some(registry.bind::<wl_shm::WlShm, _, _>(name, version.min(1), qh, ()));
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell =
                        Some(registry.bind::<ZwlrLayerShellV1, _, _>(name, version.min(4), qh, ()));
                }
                "wl_output" => {
                    let proxy =
                        registry.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, name);
                    state.outputs.insert(name, (proxy, format!("WL-{name}"), 1));
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((proxy, out_name, _)) = state.outputs.remove(&name) {
                    proxy.release();
                    if let Some(entry) = state.surfaces.get_mut(&out_name) {
                        entry.closed = true;
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for LayerShellState {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for LayerShellState {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for LayerShellState {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for LayerShellState {
    fn event(
        state: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            let released_id = proxy.id();
            for entry in state.surfaces.values_mut() {
                if entry
                    .buffer
                    .as_ref()
                    .is_some_and(|b| b.buffer.id() == released_id)
                {
                    entry.released = true;
                }
                if let Some(i) = entry
                    .retired
                    .iter()
                    .position(|b| b.buffer.id() == released_id)
                {
                    let frame = entry.retired.swap_remove(i);
                    if entry.painted.as_ref().is_some_and(Painted::animated) {
                        entry.spare = Some(frame);
                    }
                }
            }
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for LayerShellState {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerShellV1, ()> for LayerShellState {
    fn event(
        _: &mut Self,
        _: &ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, u32> for LayerShellState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        global_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Name { name } => {
                if let Some(entry) = state.outputs.get_mut(global_name) {
                    entry.1 = name;
                }
            }
            wl_output::Event::Scale { factor } => {
                if let Some(entry) = state.outputs.get_mut(global_name) {
                    entry.2 = factor.max(1);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, String> for LayerShellState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        output_name: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                proxy.ack_configure(serial);
                if let Some(entry) = state.surfaces.get_mut(output_name) {
                    if width > 0 {
                        entry.configured_width = width;
                    }
                    if height > 0 {
                        entry.configured_height = height;
                    }
                    entry.configured = true;
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                if let Some(entry) = state.surfaces.get_mut(output_name) {
                    entry.closed = true;
                }
            }
            _ => {}
        }
    }
}

/// Manages live `zwlr_layer_shell_v1` poster curtain surfaces across Wayland outputs.
pub struct LayerShellManager {
    conn: Connection,
    queue: EventQueue<LayerShellState>,
    state: LayerShellState,
}

impl LayerShellManager {
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env()
            .context("Could not connect to Wayland compositor for layer-shell")?;
        let mut queue = conn.new_event_queue::<LayerShellState>();
        let qh = queue.handle();
        let _registry = conn.display().get_registry(&qh, ());
        let mut state = LayerShellState {
            compositor: None,
            shm: None,
            layer_shell: None,
            outputs: HashMap::new(),
            surfaces: HashMap::new(),
        };
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;
        if state.compositor.is_none() || state.shm.is_none() || state.layer_shell.is_none() {
            bail!(
                "Compositor lacks required layer-shell globals (compositor={}, shm={}, zwlr_layer_shell_v1={})",
                state.compositor.is_some(),
                state.shm.is_some(),
                state.layer_shell.is_some()
            );
        }
        Ok(Self { conn, queue, state })
    }

    pub fn active_outputs(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .state
            .surfaces
            .values()
            .filter(|s| s.is_visible())
            .map(|s| s.output_name.clone())
            .collect();
        names.sort();
        names
    }

    pub fn clear_all(&mut self) {
        for (_, entry) in self.state.surfaces.drain() {
            entry.destroy();
        }
        let _ = self.conn.flush();
    }

    /// Reads what the compositor has sent: new sizes, closed surfaces, added and removed outputs.
    pub fn read_events(&mut self) -> Result<()> {
        self.queue
            .roundtrip(&mut self.state)
            .context("Wayland layer-shell connection failed")?;
        Ok(())
    }

    /// Whether the connection is beyond repair, for example after a protocol error.
    pub fn is_broken(&self) -> bool {
        self.conn.roundtrip().is_err()
    }

    /// Synchronizes curtain surfaces for target outputs using either solid background color
    /// or composed RGBA artwork. Skips SHM reallocation when a surface already shows the wanted
    /// artwork at its current size.
    pub fn sync_targets(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        composed_by_dim: &HashMap<(u16, u16), ComposedPoster>,
    ) -> Result<()> {
        // Hotplugged outputs, closed surfaces and new sizes have to be known before targets are
        // resolved. An output announced in the first roundtrip tells its name in the second.
        self.read_events()?;
        if targets
            .iter()
            .any(|(name, _)| !self.state.outputs.values().any(|(_, n, _)| n == name))
        {
            self.read_events()?;
        }

        let desired_layer =
            select_layer_for_protection(poster_cfg.protection_mode, poster_cfg.window_mode);
        let current_sig = ArtworkSignature::capture(poster_cfg);
        let qh = self.queue.handle();

        // Remove stale or closed surfaces.
        let target_names: Vec<&str> = targets.iter().map(|(n, _)| n.as_str()).collect();
        let stale: Vec<String> = self
            .state
            .surfaces
            .iter()
            .filter(|(k, v)| {
                v.closed || v.layer != desired_layer || !target_names.contains(&k.as_str())
            })
            .map(|(k, _)| k.clone())
            .collect();
        for name in stale {
            if let Some(entry) = self.state.surfaces.remove(&name) {
                entry.destroy();
            }
        }

        let compositor = self
            .state
            .compositor
            .as_ref()
            .ok_or_else(|| anyhow!("wl_compositor unavailable"))?
            .clone();
        let layer_shell = self
            .state
            .layer_shell
            .as_ref()
            .ok_or_else(|| anyhow!("zwlr_layer_shell_v1 unavailable"))?
            .clone();

        for (out_name, rect) in targets {
            let Some((wl_out, _, _)) = self
                .state
                .outputs
                .values()
                .find(|(_, n, _)| n == out_name)
                .cloned()
            else {
                continue; // reported at the end
            };

            if !self.state.surfaces.contains_key(out_name) {
                let surface = compositor.create_surface(&qh, ());
                let layer_surface = layer_shell.get_layer_surface(
                    &surface,
                    Some(&wl_out),
                    desired_layer,
                    "perdeon-poster".to_string(),
                    &qh,
                    out_name.clone(),
                );
                layer_surface
                    .set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
                layer_surface.set_exclusive_zone(-1);
                layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer_surface.set_size(0, 0);
                surface.commit();

                self.state.surfaces.insert(
                    out_name.clone(),
                    ActiveLayerSurface {
                        output_name: out_name.clone(),
                        surface,
                        layer_surface,
                        buffer: None,
                        spare: None,
                        released: false,
                        retired: Vec::new(),
                        configured_width: u32::from(rect.width),
                        configured_height: u32::from(rect.height),
                        configured: false,
                        closed: false,
                        layer: desired_layer,
                        painted: None,
                    },
                );
            }
        }

        // Wait for compositor configure events before attaching SHM buffers.
        let deadline = Instant::now() + CONFIGURE_TIMEOUT;
        while self.awaits_configure() {
            self.read_events()?;
            if !self.awaits_configure() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        self.paint_buffers(targets, poster_cfg, composed_by_dim, &current_sig)
    }

    /// Video can only repaint a configured curtain. It cannot create, retarget, raise
    /// or remove surfaces while the layout controller is processing a topology change.
    pub fn present_frame(
        &mut self,
        targets: &[(String, Rect)],
        cfg: &PosterConfig,
        cache: &HashMap<(u16, u16), ComposedPoster>,
        signature: &ArtworkSignature,
    ) -> Result<()> {
        self.read_events()?;
        self.paint_buffers(targets, cfg, cache, signature)
    }

    fn paint_buffers(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        composed_by_dim: &HashMap<(u16, u16), ComposedPoster>,
        current_sig: &ArtworkSignature,
    ) -> Result<()> {
        let qh = self.queue.handle();
        let shm = self
            .state
            .shm
            .as_ref()
            .ok_or_else(|| anyhow!("wl_shm unavailable"))?;
        for (out_name, rect) in targets {
            let output_scale = self
                .state
                .outputs
                .values()
                .find(|(_, n, _)| n == out_name)
                .map(|(_, _, sc)| (*sc).max(1))
                .unwrap_or(1);

            let Some(entry) = self.state.surfaces.get_mut(out_name) else {
                continue;
            };
            if !entry.configured || entry.closed {
                // Layer-shell protocol forbids attaching a buffer prior to initial configure.
                continue;
            }

            let logical_w = entry.configured_width.max(1);
            let logical_h = entry.configured_height.max(1);
            let composed = composed_by_dim
                .get(&(rect.width, rect.height))
                .filter(|c| &c.signature == current_sig && !c.rgba().is_empty());
            let wanted = Painted {
                width: logical_w,
                height: logical_h,
                background: poster_cfg.background_color.rgba(),
                artwork: composed.map(|c| (c.signature.clone(), c.width, c.height, c.frame)),
            };
            if let Some(painted) = &entry.painted {
                // While new artwork is still being composed the old one stays, as long as it covers
                // the output.
                let awaits_artwork =
                    composed.is_none() && (painted.width, painted.height) == (logical_w, logical_h);
                if painted == &wanted || awaits_artwork {
                    continue;
                }
            }

            // Determine buffer pixel size and buffer_scale (supports both 1x logical and HiDPI
            // physical artwork without silently replacing HiDPI artwork with solid color).
            let (buf_w, buf_h, buf_scale, argb_bytes) = if let Some(comp) = composed {
                if comp.width == logical_w && comp.height == logical_h {
                    (
                        logical_w,
                        logical_h,
                        1i32,
                        pack_rgba_to_wayland_argb8888(comp.rgba()),
                    )
                } else if comp.width == logical_w.saturating_mul(output_scale as u32)
                    && comp.height == logical_h.saturating_mul(output_scale as u32)
                {
                    (
                        comp.width,
                        comp.height,
                        output_scale,
                        pack_rgba_to_wayland_argb8888(comp.rgba()),
                    )
                } else {
                    // Resize composed image on-the-fly if compositor configured different logical size.
                    let resized =
                        image::RgbaImage::from_raw(comp.width, comp.height, comp.rgba().to_vec())
                            .map(|img| {
                                image::imageops::resize(
                                    &img,
                                    logical_w,
                                    logical_h,
                                    image::imageops::FilterType::Triangle,
                                )
                                .into_raw()
                            });
                    match resized {
                        Some(raw) => (
                            logical_w,
                            logical_h,
                            1i32,
                            pack_rgba_to_wayland_argb8888(&raw),
                        ),
                        None => (
                            logical_w,
                            logical_h,
                            1i32,
                            solid_argb8888_buffer(
                                logical_w,
                                logical_h,
                                poster_cfg.background_color.rgba(),
                            ),
                        ),
                    }
                }
            } else {
                (
                    logical_w,
                    logical_h,
                    1i32,
                    solid_argb8888_buffer(logical_w, logical_h, poster_cfg.background_color.rgba()),
                )
            };

            // Only reuse a buffer once the compositor has explicitly released it.
            let frame = if let Some(frame) = entry.spare.take().filter(|b| b.size == (buf_w, buf_h))
            {
                frame.file.write_all_at(&argb_bytes, 0)?;
                frame
            } else {
                create_shm_buffer(shm, &qh, buf_w, buf_h, &argb_bytes)?
            };
            entry.surface.set_buffer_scale(buf_scale);
            entry.surface.attach(Some(&frame.buffer), 0, 0);
            entry
                .surface
                .damage_buffer(0, 0, buf_w as i32, buf_h as i32);
            entry.surface.commit();

            // Retire old buffer ONLY after committing the replacement, freeing on wl_buffer.release.
            let old_buf = entry.buffer.replace(frame);
            let released = std::mem::take(&mut entry.released);
            if let Some(old) = old_buf {
                if released {
                    if wanted.animated() {
                        entry.spare = Some(old);
                    }
                } else {
                    entry.retired.push(old);
                }
                // Cap retired queue defensively if a compositor never emits Release.
                if entry.retired.len() > 2 {
                    entry.retired.remove(0);
                }
            }
            let has_artwork = wanted.artwork.is_some();
            entry.painted = Some(wanted);
            debug!(
                output = %out_name,
                width = buf_w,
                height = buf_h,
                scale = buf_scale,
                has_artwork,
                "Committed Wayland layer-shell poster surface"
            );
        }

        self.conn.flush()?;
        require_all_covered(targets, &self.active_outputs())
    }

    fn awaits_configure(&self) -> bool {
        let mut surfaces = self.state.surfaces.values();
        surfaces.any(|s| !s.configured && !s.closed)
    }
}

/// How long a compositor may take to tell a new surface its size.
const CONFIGURE_TIMEOUT: Duration = Duration::from_millis(200);

/// Fails with the names of the targets that no curtain covers. Outputs that mirror each other have
/// the same area, and a curtain on one of them is seen on all: Hyprland offers no other place for it.
pub(super) fn require_all_covered(targets: &[(String, Rect)], covered: &[String]) -> Result<()> {
    let areas: Vec<Rect> = targets
        .iter()
        .filter(|(name, _)| covered.contains(name))
        .map(|(_, rect)| *rect)
        .collect();
    let missing: Vec<&str> = targets
        .iter()
        .filter(|(_, rect)| !areas.contains(rect))
        .map(|(name, _)| name.as_str())
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    bail!(
        "The desktop did not show the poster on {}",
        missing.join(" and ")
    )
}

impl Drop for LayerShellManager {
    fn drop(&mut self) {
        self.clear_all();
    }
}

fn solid_argb8888_buffer(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let px = [rgba[2], rgba[1], rgba[0], 0xFF];
    let total = (width as usize).saturating_mul(height as usize);
    let mut buf = Vec::with_capacity(total.saturating_mul(4));
    for _ in 0..total {
        buf.extend_from_slice(&px);
    }
    buf
}

fn create_shm_buffer(
    shm: &wl_shm::WlShm,
    qh: &QueueHandle<LayerShellState>,
    width: u32,
    height: u32,
    argb_bytes: &[u8],
) -> Result<ShmFrame> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let seq = SHM_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("perdeon-wl-shm-{}-{seq}", std::process::id()));

    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| {
            format!(
                "Failed to create Wayland SHM backing file {}",
                path.display()
            )
        })?;
    // Immediately unlink while keeping the open fd so zero files remain on crash.
    std::fs::remove_file(&path)?;

    file.write_all(argb_bytes)?;
    file.flush()?;
    file.seek(SeekFrom::Start(0))?;

    let size_i32 = i32::try_from(argb_bytes.len()).context("Wayland SHM buffer exceeds i32")?;
    let stride = i32::try_from(width.saturating_mul(4)).context("Stride overflow")?;
    let pool = shm.create_pool(file.as_fd(), size_i32, qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        stride,
        wl_shm::Format::Xrgb8888,
        qh,
        (),
    );
    Ok(ShmFrame {
        pool,
        buffer,
        file,
        size: (width, height),
    })
}
