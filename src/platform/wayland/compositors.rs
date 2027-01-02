//! Optional compositor-specific Wayland adapters (Hyprland IPC, Sway IPC, GNOME Mutter D-Bus,
//! KDE KScreen) kept decoupled from the core domain and `zwlr_*` protocol client.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use tracing::warn;
use zbus::zvariant::{OwnedValue, Value};

use crate::config::{PosterConfig, ProtectionMode};
use crate::core::types::{
    effective_dimensions, scale_factor, LayoutPlan, ModeInfo, OutputInfo, OutputPlan, Rect,
    ScreenTopology, ROTATION_270_BIT, ROTATION_90_BIT,
};
use crate::platform::wayland::protocol::{require_all_covered, wayland_transform_to_rotation_mask};
use crate::poster::{ArtworkSignature, ComposedPoster};

/// Runs blocking D-Bus work on a thread of its own. The blocking zbus API drives a runtime itself,
/// which panics when it is called from inside the Tokio runtime of the daemon or the CLI.
pub fn off_runtime<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| match scope.spawn(work).join() {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    })
}

/// Compositors report refresh rates with two or three decimals; 59.94 and 60 Hz stay different.
pub(super) fn same_refresh(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

/// Mode the plan asks for, looked up by the output's name because ids differ between queries.
pub(super) fn planned_mode<'a>(
    topology: &'a ScreenTopology,
    target: &OutputPlan,
) -> Option<&'a ModeInfo> {
    let output = topology.find_output(&target.name)?;
    output
        .available_modes
        .iter()
        .find(|m| m.id == target.mode_id)
        .or(output.current_mode.as_ref())
        .or(output.preferred_mode.as_ref())
}

/// Desktop scale the plan asks for. Plans carry logical sizes, so the scale follows from the panel
/// mode. The live scale wins when it already gives that size, because it is not rounded.
pub(super) fn planned_scale(topology: &ScreenTopology, target: &OutputPlan, live: f64) -> f64 {
    let live = if live.is_finite() && live > 0.1 {
        live
    } else {
        1.0
    };
    let Some(mode) = planned_mode(topology, target) else {
        return live;
    };
    let (physical, _) = effective_dimensions(mode.width, mode.height, target.rotation);
    if logical_scaled(physical, live).abs_diff(target.width) <= 1 {
        live
    } else {
        scale_factor(physical, target.width)
    }
}

// ---------------------------------------------------------------------------
// 1. Hyprland Native Unix Socket IPC
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HyprMonitorJson {
    id: i32,
    name: String,
    width: u16,
    height: u16,
    refresh_rate: f64,
    x: i32,
    y: i32,
    #[serde(default = "default_scale_one")]
    scale: f64,
    #[serde(default)]
    transform: i32,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    available_modes: Vec<String>,
    /// Id of the monitor shown here, or "none".
    #[serde(default)]
    mirror_of: String,
    #[serde(default)]
    current_format: String,
    // Missing in older versions, and never a reason to reject the rest.
    #[serde(default)]
    color_management_preset: serde_json::Value,
    #[serde(default)]
    sdr_brightness: serde_json::Value,
    #[serde(default)]
    sdr_saturation: serde_json::Value,
    #[serde(default)]
    vrr: serde_json::Value,
}

impl HyprMonitorJson {
    fn logical_rect(&self) -> Rect {
        let rot = wayland_transform_to_rotation_mask(self.transform);
        let (w, h) = effective_dimensions(self.width, self.height, rot);
        Rect::new(
            self.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            self.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            logical_scaled(w, self.scale),
            logical_scaled(h, self.scale),
        )
    }
}

fn hypr_mirror_source<'a>(
    mons: &'a [HyprMonitorJson],
    monitor: &HyprMonitorJson,
) -> Option<&'a HyprMonitorJson> {
    mons.iter()
        .find(|m| !m.disabled && m.name != monitor.name && m.id.to_string() == monitor.mirror_of)
}

fn default_scale_one() -> f64 {
    1.0
}

fn logical_scaled(physical: u16, scale: f64) -> u16 {
    let s = if scale.is_finite() && scale > 0.1 {
        scale
    } else {
        1.0
    };
    ((f64::from(physical) / s).round() as u32).clamp(1, u32::from(u16::MAX)) as u16
}

fn rotation_mask_to_hypr_transform(rot: u16) -> u8 {
    if rot & ROTATION_90_BIT != 0 {
        1
    } else if rot & 4 != 0 {
        2
    } else if rot & ROTATION_270_BIT != 0 {
        3
    } else {
        0
    }
}

fn rotation_mask_to_sway_transform(rot: u16) -> &'static str {
    if rot & ROTATION_90_BIT != 0 {
        "90"
    } else if rot & 4 != 0 {
        "180"
    } else if rot & ROTATION_270_BIT != 0 {
        "270"
    } else {
        "normal"
    }
}

/// Identifies outputs in a mirror `LayoutPlan` that should mirror the primary output (those sharing
/// the primary output's `(x, y)` coordinates — leaving `extra_working_outputs` unmirrored!).
pub fn extract_mirror_targets(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
) -> (String, Vec<String>) {
    let primary_plan = plan
        .outputs
        .iter()
        .find(|o| o.output_id == plan.primary_output_id)
        .or_else(|| plan.outputs.first());
    let Some(prim) = primary_plan else {
        return (String::new(), Vec::new());
    };
    let primary_name = topology
        .outputs
        .iter()
        .find(|o| o.id == prim.output_id)
        .map(|o| o.name.clone())
        .unwrap_or_else(|| prim.name.clone());
    let mirrored: Vec<String> = plan
        .outputs
        .iter()
        .filter(|o| o.name != primary_name && o.x == prim.x && o.y == prim.y)
        .map(|o| o.name.clone())
        .collect();
    (primary_name, mirrored)
}

/// The output whose picture `target` shows, which is `target` itself if it stands alone. Outputs at
/// the same place of a plan share one picture. Whose it is was not recorded, so the choice falls on
/// an output others show already (`is_shown`), then on the primary output, then on the one with the
/// smallest `misfit`, and then on the first one.
fn picture_source<'a, M: Ord>(
    plan: &'a LayoutPlan,
    target: &'a OutputPlan,
    is_shown: impl Fn(&str) -> bool,
    misfit: impl Fn(&OutputPlan) -> M,
) -> &'a OutputPlan {
    let here = plan
        .outputs
        .iter()
        .filter(|o| (o.x, o.y) == (target.x, target.y));
    here.min_by_key(|o| {
        let is_primary = o.output_id == plan.primary_output_id;
        (!is_shown(&o.name), !is_primary, misfit(o))
    })
    .unwrap_or(target)
}

pub fn hyprland_socket_path() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if sig.is_empty() {
        return None;
    }
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let candidate = PathBuf::from(runtime)
            .join("hypr")
            .join(&sig)
            .join(".socket.sock");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let legacy = PathBuf::from("/tmp/hypr").join(sig).join(".socket.sock");
    legacy.exists().then_some(legacy)
}

pub fn hyprland_ipc_request(socket: &std::path::Path, request: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket)
        .with_context(|| format!("Could not connect to Hyprland IPC {}", socket.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request.as_bytes())?;
    let mut out = String::new();
    stream.read_to_string(&mut out)?;
    Ok(out)
}

pub fn parse_hyprland_monitors_json(raw: &str) -> Result<ScreenTopology> {
    let mons: Vec<HyprMonitorJson> =
        serde_json::from_str(raw).context("Invalid Hyprland j/monitors JSON")?;
    let mut outputs = Vec::with_capacity(mons.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;

    let shows_itself = |m: &HyprMonitorJson| !m.disabled && hypr_mirror_source(&mons, m).is_none();
    let primary_idx = mons
        .iter()
        .position(|m| shows_itself(m) && m.x == 0 && m.y == 0)
        .or_else(|| mons.iter().position(|m| shows_itself(m) && m.focused))
        .or_else(|| mons.iter().position(shows_itself));

    for (idx, m) in mons.iter().enumerate() {
        // Hyprland reports the same id (-1) for every monitor that is switched off.
        let id = idx as u32 + 1;
        let rot = wayland_transform_to_rotation_mask(m.transform);
        let mut available_modes = Vec::new();
        for (mid, mode_str) in m.available_modes.iter().enumerate() {
            if let Some(parsed) = parse_hypr_mode_string((mid as u32) + 1, mode_str) {
                available_modes.push(parsed);
            }
        }
        let current_mode = ModeInfo {
            id: available_modes
                .iter()
                .filter(|am| (am.width, am.height) == (m.width, m.height))
                .min_by(|a, b| {
                    let off = |mode: &ModeInfo| (mode.refresh_hz - m.refresh_rate).abs();
                    off(a).total_cmp(&off(b))
                })
                .filter(|am| (am.refresh_hz - m.refresh_rate).abs() < 1.0)
                .map(|am| am.id)
                .unwrap_or(idx as u32 + 1000),
            width: m.width,
            height: m.height,
            refresh_hz: m.refresh_rate,
        };
        if available_modes.is_empty() {
            available_modes.push(current_mode.clone());
        }
        let preferred_mode = available_modes.first().cloned();
        // A mirrored monitor keeps a position of its own that means nothing: it shows its source.
        let geometry = (!m.disabled).then(|| {
            let r = hypr_mirror_source(&mons, m).unwrap_or(m).logical_rect();
            max_r = max_r.max(r.right());
            max_b = max_b.max(r.bottom());
            r
        });

        outputs.push(OutputInfo {
            id,
            name: m.name.clone(),
            connected: true,
            is_primary: primary_idx == Some(idx),
            crtc: (!m.disabled).then_some(id),
            geometry,
            current_mode: (!m.disabled).then_some(current_mode),
            preferred_mode,
            available_modes,
            available_crtcs: vec![id],
            rotation: rot,
            mm_width: 0,
            mm_height: 0,
        });
    }

    Ok(ScreenTopology {
        screen_width: max_r.clamp(0, i32::from(u16::MAX)) as u16,
        screen_height: max_b.clamp(0, i32::from(u16::MAX)) as u16,
        min_width: 320,
        max_width: 32768,
        min_height: 200,
        max_height: 32768,
        outputs,
    })
}

fn parse_hypr_mode_string(id: u32, raw: &str) -> Option<ModeInfo> {
    let trimmed = raw.trim().trim_end_matches("Hz");
    let (res, hz_str) = trimmed.split_once('@')?;
    let (w_str, h_str) = res.split_once('x')?;
    Some(ModeInfo {
        id,
        width: w_str.parse().ok()?,
        height: h_str.parse().ok()?,
        refresh_hz: hz_str.parse().ok()?,
    })
}

/// Target state of one Hyprland monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct HyprlandRule {
    pub name: String,
    pub enabled: bool,
    /// Width, height and refresh rate; `None` leaves the choice to the monitor.
    pub mode: Option<(u16, u16, f64)>,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: u8,
    /// Settings that a new rule of the classic language would reset, as further arguments of it.
    pub kept_settings: String,
    pub mirror: Option<String>,
}

impl HyprlandRule {
    fn from_live(m: &HyprMonitorJson) -> Self {
        let mut kept_settings = String::new();
        if m.current_format.contains("2101010") {
            kept_settings.push_str(",bitdepth,10");
        }
        if let Some(preset) = m.color_management_preset.as_str() {
            if !matches!(preset, "" | "srgb") {
                kept_settings.push_str(&format!(",cm,{preset}"));
            }
        }
        for (name, value) in [
            ("sdrbrightness", &m.sdr_brightness),
            ("sdrsaturation", &m.sdr_saturation),
        ] {
            if let Some(value) = value.as_f64().filter(|v| (v - 1.0).abs() > 0.001) {
                kept_settings.push_str(&format!(",{name},{value}"));
            }
        }
        if m.vrr == true {
            // Hyprland only tells whether it is on, not whether that was meant for fullscreen only.
            kept_settings.push_str(",vrr,1");
        }
        Self {
            name: m.name.clone(),
            enabled: !m.disabled,
            mode: Some((m.width, m.height, m.refresh_rate)),
            x: m.x,
            y: m.y,
            scale: m.scale,
            transform: m.transform.clamp(0, 7) as u8,
            kept_settings,
            mirror: None,
        }
    }

    fn mode_text(&self) -> String {
        match self.mode {
            Some((w, h, hz)) if hz > 1.0 => format!("{w}x{h}@{hz:.3}"),
            Some((w, h, _)) => format!("{w}x{h}"),
            None => "preferred".to_string(),
        }
    }

    fn scale_text(&self) -> String {
        let scale = if self.scale.is_finite() && self.scale > 0.1 {
            self.scale
        } else {
            1.0
        };
        let text = format!("{scale:.4}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }

    /// Request for the classic configuration language (removed in Hyprland 0.57).
    pub fn keyword_request(&self) -> String {
        if !self.enabled {
            return format!("keyword monitor {},disable", self.name);
        }
        let mut rule = format!(
            "keyword monitor {},{},{}x{},{},transform,{}",
            self.name,
            self.mode_text(),
            self.x,
            self.y,
            self.scale_text(),
            self.transform
        );
        rule.push_str(&self.kept_settings);
        if let Some(source) = &self.mirror {
            rule.push_str(&format!(",mirror,{source}"));
        }
        rule
    }

    /// Call for the Lua configuration. Rules are merged into the previous ones there: "disabled" and
    /// "mirror" have to be reset explicitly, and whatever is not named keeps the user's setting.
    pub fn lua_call(&self) -> String {
        let name = lua_string(&self.name);
        if !self.enabled {
            return format!("hl.monitor({{ output = {name}, disabled = true }})");
        }
        format!(
            "hl.monitor({{ output = {name}, disabled = false, mode = \"{}\", position = \"{}x{}\", scale = {}, transform = {}, mirror = {} }})",
            self.mode_text(),
            self.x,
            self.y,
            self.scale_text(),
            self.transform,
            lua_string(self.mirror.as_deref().unwrap_or_default())
        )
    }
}

fn lua_string(raw: &str) -> String {
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Sends monitor rules in whichever configuration language the running Hyprland understands.
pub fn send_hyprland_rules(socket: &std::path::Path, rules: &[HyprlandRule]) -> Result<()> {
    let accepted = |reply: &str| reply.trim().eq_ignore_ascii_case("ok");
    for rule in rules {
        let request = rule.keyword_request();
        let reply = hyprland_ipc_request(socket, &request)?;
        if accepted(&reply) {
            continue;
        }
        if !reply.contains("unknown request") && !reply.contains("eval") {
            bail!("Hyprland rejected `{request}`: {}", reply.trim());
        }
        // 0.57 no longer knows "keyword", 0.55 and 0.56 refuse it with a Lua configuration.
        let calls: Vec<String> = rules.iter().map(HyprlandRule::lua_call).collect();
        let request = format!("eval {}", calls.join("\n"));
        let reply = hyprland_ipc_request(socket, &request)?;
        if !accepted(&reply) {
            bail!("Hyprland rejected `{request}`: {}", reply.trim());
        }
        return Ok(());
    }
    Ok(())
}

pub fn query_hyprland_topology() -> Result<ScreenTopology> {
    let sock = hyprland_socket_path().ok_or_else(|| anyhow!("Hyprland IPC socket not found"))?;
    let raw = hyprland_ipc_request(&sock, "j/monitors all")?;
    parse_hyprland_monitors_json(&raw)
}

fn hyprland_live() -> Result<(PathBuf, Vec<HyprMonitorJson>)> {
    let sock = hyprland_socket_path().ok_or_else(|| anyhow!("Hyprland IPC socket not found"))?;
    let raw = hyprland_ipc_request(&sock, "j/monitors all")?;
    let mons = serde_json::from_str(&raw).context("Invalid Hyprland j/monitors JSON")?;
    Ok((sock, mons))
}

/// Applies a layout in which outputs at the same place mirror each other. `switch_off` names outputs
/// that have to be disabled.
pub fn apply_hyprland_layout(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    switch_off: &[String],
) -> Result<bool> {
    let (sock, live_mons) = hyprland_live()?;
    let source_of = |m: &HyprMonitorJson| {
        let source = hypr_mirror_source(&live_mons, m).filter(|_| !m.disabled);
        source.map(|source| source.name.as_str())
    };
    let is_shown = |name: &str| live_mons.iter().any(|m| source_of(m) == Some(name));
    let mut rules = Vec::new();
    for target in &plan.outputs {
        let live = live_mons
            .iter()
            .find(|m| m.name == target.name)
            .ok_or_else(|| anyhow!("Hyprland does not report the output {}", target.name))?;
        // The first one is also the only one that works: Hyprland goes through its monitors in this
        // order and does not mirror one that is still a mirror itself.
        let source = picture_source(plan, target, is_shown, |_| ());
        let mirror = (source.name != target.name).then(|| source.name.clone());
        let transform = if wayland_transform_to_rotation_mask(live.transform) == target.rotation {
            live.transform.clamp(0, 7) as u8 // keeps a flipped monitor flipped
        } else {
            rotation_mask_to_hypr_transform(target.rotation)
        };
        let rule = HyprlandRule {
            enabled: true,
            mode: planned_mode(topology, target).map(|m| (m.width, m.height, m.refresh_hz)),
            x: i32::from(target.x),
            y: i32::from(target.y),
            scale: match mirror {
                Some(_) => live.scale, // the plan has the size of the source
                None => planned_scale(topology, target, live.scale),
            },
            transform,
            mirror,
            ..HyprlandRule::from_live(live)
        };
        let in_place = |name: &str| {
            let mut stands_alone = live_mons.iter().filter(|m| source_of(m).is_none());
            stands_alone.any(|m| m.name == name && !m.disabled && (m.x, m.y) == (rule.x, rule.y))
        };
        let same_mode = rule.mode.map_or(true, |(w, h, hz)| {
            (live.width, live.height) == (w, h) && same_refresh(live.refresh_rate, hz)
        });
        let satisfied = !live.disabled
            && match source_of(live) {
                Some(shown) => rule.mirror.as_deref() == Some(shown),
                None => in_place(&live.name) && in_place(&source.name),
            }
            && live.transform == i32::from(rule.transform)
            && (live.scale - rule.scale).abs() < 0.01
            && same_mode;
        if !satisfied {
            rules.push(rule);
        }
    }
    rules.sort_by_key(|rule| rule.mirror.is_some());
    rules.extend(hyprland_off_rules(&live_mons, switch_off));
    if rules.is_empty() {
        return Ok(false);
    }
    send_hyprland_rules(&sock, &rules)?;
    Ok(true)
}

/// Rules that disable those of `names` that are still on.
fn hyprland_off_rules<'a>(
    live: &'a [HyprMonitorJson],
    names: &'a [String],
) -> impl Iterator<Item = HyprlandRule> + 'a {
    live.iter()
        .filter(|m| !m.disabled && names.contains(&m.name))
        .map(|m| HyprlandRule {
            enabled: false,
            ..HyprlandRule::from_live(m)
        })
}

/// Mirrors `poster_names` onto the primary. `switch_off` names outputs that have to be disabled.
pub fn apply_hyprland_mirror(
    primary_name: &str,
    poster_names: &[String],
    switch_off: &[String],
) -> Result<bool> {
    if poster_names.is_empty() || primary_name.is_empty() {
        return Ok(false);
    }
    let (sock, live_mons) = hyprland_live()?;
    let mut rules = Vec::new();
    for name in poster_names {
        let live = live_mons
            .iter()
            .find(|m| &m.name == name)
            .ok_or_else(|| anyhow!("Hyprland does not report the output {name}"))?;
        if !live.disabled
            && hypr_mirror_source(&live_mons, live).is_some_and(|m| m.name == primary_name)
        {
            continue;
        }
        rules.push(HyprlandRule {
            enabled: true,
            // A monitor that is off has no mode worth keeping.
            mode: (!live.disabled).then_some((live.width, live.height, live.refresh_rate)),
            mirror: Some(primary_name.to_string()),
            ..HyprlandRule::from_live(live)
        });
    }
    rules.extend(hyprland_off_rules(&live_mons, switch_off));
    if rules.is_empty() {
        return Ok(false);
    }
    send_hyprland_rules(&sock, &rules)?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 2. Sway Native Binary IPC (`i3-ipc`)
// ---------------------------------------------------------------------------

pub const SWAY_IPC_RUN_COMMAND: u32 = 0;
pub const SWAY_IPC_GET_OUTPUTS: u32 = 3;

pub fn sway_ipc_encode(msg_type: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.extend_from_slice(b"i3-ipc");
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&msg_type.to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

pub fn sway_ipc_decode_header(header: &[u8; 14]) -> Result<(u32, u32)> {
    if &header[0..6] != b"i3-ipc" {
        bail!("Invalid Sway IPC magic header");
    }
    let len = u32::from_le_bytes([header[6], header[7], header[8], header[9]]);
    let msg_type = u32::from_le_bytes([header[10], header[11], header[12], header[13]]);
    Ok((len, msg_type))
}

pub fn sway_ipc_roundtrip(msg_type: u32, payload: &[u8]) -> Result<String> {
    let sock = std::env::var("SWAYSOCK").context("SWAYSOCK is not set")?;
    let mut stream =
        UnixStream::connect(&sock).with_context(|| format!("Could not connect to {sock}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(&sway_ipc_encode(msg_type, payload))?;

    let mut hdr = [0u8; 14];
    stream.read_exact(&mut hdr)?;
    let (len, _) = sway_ipc_decode_header(&hdr)?;
    if len > 16 * 1024 * 1024 {
        bail!("Sway IPC response too large ({len} bytes)");
    }
    let mut body = vec![0u8; len as usize];
    stream.read_exact(&mut body)?;
    String::from_utf8(body).context("Non-UTF8 Sway IPC payload")
}

#[derive(Debug, Deserialize)]
struct SwayOutputJson {
    name: String,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    focused: bool,
    #[serde(default = "default_scale_one")]
    scale: f64,
    #[serde(default)]
    transform: Option<String>,
    rect: SwayRectJson,
    #[serde(default)]
    current_mode: Option<SwayModeJson>,
    #[serde(default)]
    modes: Vec<SwayModeJson>,
}

#[derive(Debug, Deserialize)]
struct SwayRectJson {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Debug, Deserialize)]
struct SwayModeJson {
    width: u16,
    height: u16,
    refresh: i32,
}

pub fn parse_sway_outputs_json(raw: &str) -> Result<ScreenTopology> {
    let items: Vec<SwayOutputJson> =
        serde_json::from_str(raw).context("Invalid Sway GET_OUTPUTS JSON")?;
    let mut outputs = Vec::with_capacity(items.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;

    let primary_idx = items
        .iter()
        .position(|o| o.active && o.primary)
        .or_else(|| {
            items
                .iter()
                .position(|o| o.active && o.rect.x == 0 && o.rect.y == 0)
        })
        .or_else(|| items.iter().position(|o| o.active && o.focused))
        .or_else(|| items.iter().position(|o| o.active));

    for (idx, o) in items.iter().enumerate() {
        // Sway reports no id for an output that is off, and any substitute could collide with one.
        let oid = idx as u32 + 1;
        let rot = sway_transform_mask(o.transform.as_deref());
        let mut available_modes: Vec<ModeInfo> = o
            .modes
            .iter()
            .enumerate()
            .map(|(mid, m)| ModeInfo {
                id: (mid as u32) + 1,
                width: m.width,
                height: m.height,
                refresh_hz: (m.refresh.max(0) as f64) / 1000.0,
            })
            .collect();
        let current_mode = o.current_mode.as_ref().map(|cm| {
            let hz = (cm.refresh.max(0) as f64) / 1000.0;
            let listed = available_modes.iter().find(|m| {
                m.width == cm.width && m.height == cm.height && same_refresh(m.refresh_hz, hz)
            });
            listed.cloned().unwrap_or(ModeInfo {
                id: available_modes.len() as u32 + 1,
                width: cm.width,
                height: cm.height,
                refresh_hz: hz,
            })
        });
        // Custom modes and virtual outputs are missing from the list Sway reports.
        if let Some(cm) = &current_mode {
            if !available_modes.iter().any(|m| m.id == cm.id) {
                available_modes.push(cm.clone());
            }
        }
        let preferred_mode = available_modes
            .first()
            .cloned()
            .or_else(|| current_mode.clone());
        let geometry = o.active.then(|| {
            let r = Rect::new(
                o.rect.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                o.rect.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                o.rect.width.max(0).min(i32::from(u16::MAX)) as u16,
                o.rect.height.max(0).min(i32::from(u16::MAX)) as u16,
            );
            max_r = max_r.max(r.right());
            max_b = max_b.max(r.bottom());
            r
        });

        outputs.push(OutputInfo {
            id: oid,
            name: o.name.clone(),
            connected: true,
            is_primary: primary_idx == Some(idx),
            crtc: o.active.then_some(oid),
            geometry,
            current_mode,
            preferred_mode,
            available_modes,
            available_crtcs: vec![oid],
            rotation: rot,
            mm_width: 0,
            mm_height: 0,
        });
    }

    Ok(ScreenTopology {
        screen_width: max_r.clamp(0, i32::from(u16::MAX)) as u16,
        screen_height: max_b.clamp(0, i32::from(u16::MAX)) as u16,
        min_width: 320,
        max_width: 32768,
        min_height: 200,
        max_height: 32768,
        outputs,
    })
}

pub fn format_sway_output_cmd(
    name: &str,
    width: u16,
    height: u16,
    refresh_hz: f64,
    x: i16,
    y: i16,
) -> String {
    if refresh_hz > 1.0 {
        format!("output {name} enable pos {x} {y} mode {width}x{height}@{refresh_hz:.3}Hz")
    } else {
        format!("output {name} enable pos {x} {y} mode {width}x{height}")
    }
}

fn format_sway_output_cmd_full(
    name: &str,
    mode: Option<(u16, u16, f64)>,
    x: i16,
    y: i16,
    scale: f64,
    transform: &str,
) -> String {
    let mut cmd = format!("output {name} enable pos {x} {y}");
    if let Some((w, h, hz)) = mode {
        if hz > 1.0 {
            cmd.push_str(&format!(" mode {w}x{h}@{hz:.3}Hz"));
        } else {
            cmd.push_str(&format!(" mode {w}x{h}"));
        }
    }
    if scale.is_finite() && scale > 0.1 {
        cmd.push_str(&format!(" scale {scale}"));
    }
    cmd.push_str(&format!(" transform {transform}"));
    cmd
}

pub fn query_sway_topology() -> Result<ScreenTopology> {
    let raw = sway_ipc_roundtrip(SWAY_IPC_GET_OUTPUTS, b"")?;
    parse_sway_outputs_json(&raw)
}

fn sway_transform_mask(transform: Option<&str>) -> u16 {
    match transform.unwrap_or("normal") {
        "90" | "flipped-90" => ROTATION_90_BIT,
        "180" | "flipped-180" => 4,
        "270" | "flipped-270" => ROTATION_270_BIT,
        _ => 1,
    }
}

/// Applies an extended layout. `switch_off` names outputs that have to be disabled.
pub fn apply_sway_layout(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    switch_off: &[String],
) -> Result<bool> {
    let live_raw = sway_ipc_roundtrip(SWAY_IPC_GET_OUTPUTS, b"")?;
    let live_outputs: Vec<SwayOutputJson> =
        serde_json::from_str(&live_raw).context("Invalid Sway GET_OUTPUTS JSON")?;

    let mut commands = Vec::new();
    for target in &plan.outputs {
        let live = live_outputs
            .iter()
            .find(|o| o.name == target.name)
            .ok_or_else(|| anyhow!("Sway does not report the output {}", target.name))?;
        let live_transform = live.transform.as_deref().unwrap_or("normal");
        let transform = if sway_transform_mask(Some(live_transform)) == target.rotation {
            live_transform // keeps a flipped output flipped
        } else {
            rotation_mask_to_sway_transform(target.rotation)
        };
        let scale = planned_scale(topology, target, live.scale);
        let mode = planned_mode(topology, target).map(|m| (m.width, m.height, m.refresh_hz));
        let same_mode = match (mode, &live.current_mode) {
            (Some((w, h, hz)), Some(cm)) => {
                (cm.width, cm.height) == (w, h)
                    && same_refresh(f64::from(cm.refresh.max(0)) / 1000.0, hz)
            }
            (None, _) => true,
            _ => false,
        };
        let satisfied = live.active
            && (live.rect.x, live.rect.y) == (i32::from(target.x), i32::from(target.y))
            && live_transform == transform
            && (live.scale - scale).abs() < 0.01
            && same_mode;
        if !satisfied {
            commands.push(format_sway_output_cmd_full(
                &target.name,
                mode,
                target.x,
                target.y,
                scale,
                transform,
            ));
        }
    }
    for live in live_outputs
        .iter()
        .filter(|o| o.active && switch_off.contains(&o.name))
    {
        commands.push(format!("output {} disable", live.name));
    }
    if commands.is_empty() {
        return Ok(false);
    }

    for cmd in commands {
        let resp = sway_ipc_roundtrip(SWAY_IPC_RUN_COMMAND, cmd.as_bytes())?;
        if resp.contains("\"success\":false") || resp.contains("\"success\": false") {
            bail!("Sway rejected `{cmd}`: {resp}");
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// 3. GNOME Mutter `org.gnome.Mutter.DisplayConfig` D-Bus Adapter
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MutterModeInfo {
    pub id: String,
    pub width: i32,
    pub height: i32,
    pub refresh_hz: f64,
    pub is_current: bool,
    pub is_preferred: bool,
    pub preferred_scale: f64,
    /// Mutter accepts no other scales for this mode.
    pub supported_scales: Vec<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MutterPhysicalMonitor {
    pub connector: String,
    pub modes: Vec<MutterModeInfo>,
    /// Settings Mutter resets to their defaults when a new configuration does not repeat them.
    pub color_mode: Option<u32>,
    pub rgb_range: Option<u32>,
    pub underscanning: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MutterLogicalMonitor {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub transform: u32,
    pub primary: bool,
    pub connectors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MutterDisplayState {
    pub serial: u32,
    pub monitors: Vec<MutterPhysicalMonitor>,
    pub logical_monitors: Vec<MutterLogicalMonitor>,
    /// Without fractional scaling Mutter measures the desktop in physical pixels: a scaled monitor
    /// takes up its full mode size there.
    pub physical_layout: bool,
}

impl MutterDisplayState {
    fn monitor(&self, connector: &str) -> Option<&MutterPhysicalMonitor> {
        self.monitors.iter().find(|m| m.connector == connector)
    }

    fn logical_monitor(&self, connector: &str) -> Option<&MutterLogicalMonitor> {
        self.logical_monitors
            .iter()
            .find(|lm| lm.connectors.iter().any(|c| c == connector))
    }

    /// Scales by connector. Mirrored monitors share one entry named after all of them.
    pub fn own_scales(&self) -> HashMap<String, f64> {
        self.logical_monitors
            .iter()
            .map(|lm| (scale_key(&lm.connectors), lm.scale))
            .collect()
    }
}

/// `DP-1` for a monitor of its own, `DP-1+HDMI-1` for mirrored ones.
pub(super) fn scale_key(connectors: &[String]) -> String {
    let mut names: Vec<&str> = connectors.iter().map(String::as_str).collect();
    names.sort_unstable();
    names.join("+")
}

/// Pure conversion from `org.gnome.Mutter.DisplayConfig.GetCurrentState` structures -> `ScreenTopology`.
pub fn convert_mutter_state_to_topology(state: &MutterDisplayState) -> ScreenTopology {
    let mut outputs = Vec::with_capacity(state.monitors.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;

    for (idx, mon) in state.monitors.iter().enumerate() {
        let oid = (idx as u32) + 1;
        let logical = state.logical_monitor(&mon.connector);

        let valid_modes: Vec<(u32, &MutterModeInfo)> = mon
            .modes
            .iter()
            .filter(|m| m.width > 0 && m.height > 0)
            .enumerate()
            .map(|(i, m)| ((i as u32) + 1, m))
            .collect();

        let available_modes: Vec<ModeInfo> = valid_modes
            .iter()
            .map(|(id, m)| ModeInfo {
                id: *id,
                width: m.width.min(i32::from(u16::MAX)) as u16,
                height: m.height.min(i32::from(u16::MAX)) as u16,
                refresh_hz: m.refresh_hz,
            })
            .collect();

        let current_mode = valid_modes
            .iter()
            .position(|(_, m)| m.is_current)
            .and_then(|pos| available_modes.get(pos).cloned());
        let preferred_mode = valid_modes
            .iter()
            .position(|(_, m)| m.is_preferred)
            .and_then(|pos| available_modes.get(pos).cloned())
            .or_else(|| available_modes.first().cloned());

        let rot = logical
            .map(|l| wayland_transform_to_rotation_mask(l.transform as i32))
            .unwrap_or(1);

        let geometry = logical.and_then(|lm| {
            current_mode.as_ref().map(|cm| {
                let (ew, eh) = effective_dimensions(cm.width, cm.height, rot);
                let scale = if state.physical_layout { 1.0 } else { lm.scale };
                let lw = logical_scaled(ew, scale);
                let lh = logical_scaled(eh, scale);
                let r = Rect::new(
                    lm.x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    lm.y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    lw,
                    lh,
                );
                max_r = max_r.max(r.right());
                max_b = max_b.max(r.bottom());
                r
            })
        });

        outputs.push(OutputInfo {
            id: oid,
            name: mon.connector.clone(),
            connected: true,
            is_primary: logical.is_some_and(|l| l.primary),
            crtc: logical.map(|_| oid),
            geometry,
            current_mode,
            preferred_mode,
            available_modes,
            available_crtcs: vec![oid],
            rotation: rot,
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

type RawMutterMonitor = (
    (String, String, String, String),
    Vec<(
        String,
        i32,
        i32,
        f64,
        f64,
        Vec<f64>,
        HashMap<String, OwnedValue>,
    )>,
    HashMap<String, OwnedValue>,
);

type RawMutterLogical = (
    i32,
    i32,
    f64,
    u32,
    bool,
    Vec<(String, String, String, String)>,
    HashMap<String, OwnedValue>,
);

type RawMutterState = (
    u32,
    Vec<RawMutterMonitor>,
    Vec<RawMutterLogical>,
    HashMap<String, OwnedValue>,
);

fn mutter_proxy() -> Result<zbus::blocking::Proxy<'static>> {
    let conn = zbus::blocking::Connection::session()
        .context("Session D-Bus unavailable for GNOME Mutter DisplayConfig")?;
    Ok(zbus::blocking::Proxy::new(
        &conn,
        "org.gnome.Mutter.DisplayConfig",
        "/org/gnome/Mutter/DisplayConfig",
        "org.gnome.Mutter.DisplayConfig",
    )?)
}

pub fn fetch_mutter_state() -> Result<MutterDisplayState> {
    off_runtime(|| read_mutter_state(&mutter_proxy()?))
}

fn read_mutter_state(proxy: &zbus::blocking::Proxy<'_>) -> Result<MutterDisplayState> {
    let (serial, raw_mons, raw_logicals, props): RawMutterState =
        proxy.call("GetCurrentState", &())?;
    let number = |props: &HashMap<String, OwnedValue>, key: &str| {
        props.get(key).and_then(|v| u32::try_from(v).ok())
    };

    let monitors = raw_mons
        .into_iter()
        .map(
            |((connector, _, _, _), modes, props)| MutterPhysicalMonitor {
                connector,
                color_mode: number(&props, "color-mode"),
                rgb_range: number(&props, "rgb-range"),
                underscanning: props
                    .get("is-underscanning")
                    .and_then(|v| bool::try_from(v).ok())
                    .unwrap_or(false),
                modes: modes
                    .into_iter()
                    .map(
                        |(
                            id,
                            width,
                            height,
                            refresh_hz,
                            preferred_scale,
                            supported_scales,
                            mprops,
                        )| {
                            let is_current = mprops
                                .get("is-current")
                                .and_then(|v| bool::try_from(v).ok())
                                .unwrap_or(false);
                            let is_preferred = mprops
                                .get("is-preferred")
                                .and_then(|v| bool::try_from(v).ok())
                                .unwrap_or(false);
                            MutterModeInfo {
                                id,
                                width,
                                height,
                                refresh_hz,
                                is_current,
                                is_preferred,
                                preferred_scale,
                                supported_scales,
                            }
                        },
                    )
                    .collect(),
            },
        )
        .collect();

    let logical_monitors = raw_logicals
        .into_iter()
        .map(
            |(x, y, scale, transform, primary, attached, _)| MutterLogicalMonitor {
                x,
                y,
                scale,
                transform,
                primary,
                connectors: attached.into_iter().map(|(c, _, _, _)| c).collect(),
            },
        )
        .collect();

    Ok(MutterDisplayState {
        serial,
        monitors,
        logical_monitors,
        physical_layout: number(&props, "layout-mode") == Some(2),
    })
}

pub fn query_mutter_topology() -> Result<ScreenTopology> {
    let state = fetch_mutter_state()?;
    Ok(convert_mutter_state_to_topology(&state))
}

type MutterProps = HashMap<&'static str, Value<'static>>;
type MutterMonitorArg = (String, String, MutterProps);
type MutterLogicalArg = (i32, i32, f64, u32, bool, Vec<MutterMonitorArg>);

/// Applies either extended or mirrored layout via `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig`
/// using `method = 1` (temporary — never permanently overwrites user monitors.xml!).
///
/// `own_scales` are the scales seen last, see [`MutterDisplayState::own_scales`].
pub fn apply_mutter_layout(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    mirror: bool,
    own_scales: &HashMap<String, f64>,
) -> Result<bool> {
    off_runtime(|| {
        let proxy = mutter_proxy()?;
        let state = read_mutter_state(&proxy)?;
        let logicals = plan_mutter_config(&state, topology, plan, mirror, own_scales)?;
        if logicals.is_empty() || mutter_config_in_effect(&state, &logicals) {
            return Ok(false);
        }
        // method = 1u32 => temporary (not persisted to monitors.xml).
        let applied: zbus::Result<()> = proxy.call(
            "ApplyMonitorsConfig",
            &(state.serial, 1u32, logicals, MutterProps::new()),
        );
        match applied {
            Err(err) if mirror && err.to_string().contains("not adjacent") => bail!(
                "GNOME cannot mirror {}: without it the other monitors would no longer be next to \
                 each other. Move it to the edge of the arrangement in the display settings.",
                extract_mirror_targets(topology, plan).1.join(" and ")
            ),
            applied => applied?,
        }
        Ok(true)
    })
}

/// Builds the logical monitors for `ApplyMonitorsConfig`. Monitors that are not named get switched off.
pub fn plan_mutter_config(
    state: &MutterDisplayState,
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    mirror: bool,
    own_scales: &HashMap<String, f64>,
) -> Result<Vec<MutterLogicalArg>> {
    if mirror && extract_mirror_targets(topology, plan).1.is_empty() {
        return Ok(Vec::new());
    }
    let mut logicals: Vec<MutterLogicalArg> = Vec::new();
    for (idx, target) in plan.outputs.iter().enumerate() {
        let source_of = |o| picture_source(plan, o, |_| false, |_| ()).name.as_str();
        if source_of(target) != target.name {
            continue; // part of the logical monitor of its source
        }
        let others = plan.outputs.iter().filter(|o| o.name != target.name);
        let mirrors = others.filter(|o| source_of(o) == target.name);
        let mut group = vec![target.name.clone()];
        group.extend(mirrors.map(|o| o.name.clone()));
        let live = state.logical_monitor(&target.name);
        let transform = match live {
            Some(lm)
                if wayland_transform_to_rotation_mask(lm.transform as i32) == target.rotation =>
            {
                lm.transform // keeps a flipped monitor flipped
            }
            _ => u32::from(rotation_mask_to_hypr_transform(target.rotation)),
        };
        let primary =
            plan.primary_output_id == target.output_id || (plan.primary_output_id == 0 && idx == 0);
        if group.len() > 1 {
            let planned = planned_mode(topology, target);
            let Some((width, height)) = find_common_mutter_resolution(state, &group, planned)
            else {
                bail!(
                    "GNOME cannot mirror {}: these monitors have no resolution in common",
                    group.join(" and ")
                );
            };
            let modes: Vec<&MutterModeInfo> = group
                .iter()
                .filter_map(|c| {
                    // Perdeon's own mirror names no refresh rates, a recorded layout does.
                    let planned = plan.outputs.iter().find(|o| &o.name == c && !mirror);
                    let planned = planned.and_then(|o| planned_mode(topology, o));
                    resolve_mutter_mode_by_dims(
                        state,
                        c,
                        width,
                        height,
                        planned.map(|m| m.refresh_hz),
                    )
                })
                .collect();
            let scale = own_scales.get(&scale_key(&group)).copied();
            let members = group.iter().zip(&modes);
            logicals.push((
                i32::from(target.x),
                i32::from(target.y),
                closest_scale(&modes, scale.or(live.map(|lm| lm.scale)).unwrap_or(1.0)),
                transform,
                primary,
                members
                    .map(|(c, m)| (c.clone(), m.id.clone(), mutter_monitor_props(state, c)))
                    .collect(),
            ));
            continue;
        }
        let Some(mode) = resolve_mutter_mode_for_plan(state, topology, &target.name, plan) else {
            bail!("GNOME does not report the monitor {}", target.name);
        };
        // The scale of a mirror suits its monitors as long as they keep the size they have in it.
        let keeps_size = state.monitor(&target.name).is_some_and(|m| {
            let mut current = m.modes.iter().filter(|m| m.is_current);
            current.any(|m| (m.width, m.height) == (mode.width, mode.height))
        });
        let own_scale = live
            .filter(|lm| lm.connectors.len() == 1)
            .map(|lm| lm.scale)
            .or_else(|| own_scales.get(&target.name).copied())
            .or(live.filter(|_| keeps_size).map(|lm| lm.scale))
            .unwrap_or(mode.preferred_scale);
        let scale = if state.physical_layout {
            own_scale // sizes do not depend on the scale there, so the plan cannot carry it
        } else {
            planned_scale(topology, target, own_scale)
        };
        logicals.push((
            i32::from(target.x),
            i32::from(target.y),
            closest_scale(&[mode], scale),
            transform,
            primary,
            vec![(
                target.name.clone(),
                mode.id.clone(),
                mutter_monitor_props(state, &target.name),
            )],
        ));
    }

    // Mutter refuses layouts that do not start at 0,0. Mirroring leaves such a gap when the poster
    // monitor used to be on the left of the primary one.
    let left = logicals.iter().map(|lm| lm.0).min().unwrap_or(0);
    let top = logicals.iter().map(|lm| lm.1).min().unwrap_or(0);
    for lm in &mut logicals {
        lm.0 -= left;
        lm.1 -= top;
    }
    Ok(logicals)
}

fn mutter_config_in_effect(state: &MutterDisplayState, wanted: &[MutterLogicalArg]) -> bool {
    wanted.len() == state.logical_monitors.len()
        && wanted
            .iter()
            .all(|(x, y, scale, transform, primary, members)| {
                state.logical_monitors.iter().any(|lm| {
                    (lm.x, lm.y, lm.transform, lm.primary) == (*x, *y, *transform, *primary)
                        && (lm.scale - scale).abs() < 0.001
                        && lm.connectors.len() == members.len()
                        && members.iter().all(|(connector, mode_id, _)| {
                            lm.connectors.contains(connector)
                                && state.monitor(connector).is_some_and(|m| {
                                    m.modes.iter().any(|m| m.is_current && &m.id == mode_id)
                                })
                        })
                })
            })
}

/// The scale closest to `wanted` among those every mode supports.
fn closest_scale(modes: &[&MutterModeInfo], wanted: f64) -> f64 {
    let Some((first, others)) = modes.split_first() else {
        return wanted;
    };
    first
        .supported_scales
        .iter()
        .copied()
        .filter(|s| {
            others
                .iter()
                .all(|m| m.supported_scales.iter().any(|o| (o - s).abs() < 0.001))
        })
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(wanted)
}

fn mutter_monitor_props(state: &MutterDisplayState, connector: &str) -> MutterProps {
    let mut props = MutterProps::new();
    if let Some(monitor) = state.monitor(connector) {
        if let Some(mode) = monitor.color_mode {
            props.insert("color-mode", Value::U32(mode));
        }
        if let Some(range) = monitor.rgb_range {
            props.insert("rgb-range", Value::U32(range));
        }
        if monitor.underscanning {
            props.insert("underscanning", Value::Bool(true));
        }
    }
    props
}

/// Resolution all monitors support: the planned one of the first monitor, its current one, or else
/// the largest.
fn find_common_mutter_resolution(
    state: &MutterDisplayState,
    connectors: &[String],
    planned: Option<&ModeInfo>,
) -> Option<(i32, i32)> {
    let mons: Vec<&MutterPhysicalMonitor> =
        connectors.iter().filter_map(|c| state.monitor(c)).collect();
    if mons.len() != connectors.len() || mons.is_empty() {
        return None;
    }
    let primary = mons[0];
    let planned = planned.map(|m| (i32::from(m.width), i32::from(m.height)));
    let current = primary.modes.iter().find(|m| m.is_current);
    let current = current.map(|m| (m.width, m.height));
    for size in planned.into_iter().chain(current) {
        let supports = |m: &&MutterPhysicalMonitor| {
            let mut sizes = m.modes.iter().map(|m| (m.width, m.height));
            sizes.any(|s| s == size)
        };
        if mons.iter().all(supports) {
            return Some(size);
        }
    }
    primary
        .modes
        .iter()
        .filter(|m| {
            m.width > 0
                && m.height > 0
                && mons[1..].iter().all(|o| {
                    o.modes
                        .iter()
                        .any(|om| om.width == m.width && om.height == m.height)
                })
        })
        .max_by_key(|m| i64::from(m.width) * i64::from(m.height))
        .map(|m| (m.width, m.height))
}

/// Mode of the given size, closest to `target_hz` or else the current or fastest one.
fn resolve_mutter_mode_by_dims<'a>(
    state: &'a MutterDisplayState,
    connector: &str,
    width: i32,
    height: i32,
    target_hz: Option<f64>,
) -> Option<&'a MutterModeInfo> {
    state
        .monitor(connector)?
        .modes
        .iter()
        .filter(|m| m.width == width && m.height == height)
        .min_by(|a, b| match target_hz {
            Some(hz) => (a.refresh_hz - hz)
                .abs()
                .total_cmp(&(b.refresh_hz - hz).abs())
                .then(b.is_current.cmp(&a.is_current)),
            None => b
                .is_current
                .cmp(&a.is_current)
                .then(b.refresh_hz.total_cmp(&a.refresh_hz)),
        })
}

fn resolve_mutter_mode_for_plan<'a>(
    state: &'a MutterDisplayState,
    topology: &ScreenTopology,
    connector: &str,
    plan: &LayoutPlan,
) -> Option<&'a MutterModeInfo> {
    let desired = plan
        .outputs
        .iter()
        .find(|o| o.name == connector)
        .and_then(|target| {
            topology
                .outputs
                .iter()
                .find(|o| o.name == connector)
                .and_then(|o| o.available_modes.iter().find(|m| m.id == target.mode_id))
        });
    if let Some(dm) = desired {
        if let Some(mode) = resolve_mutter_mode_by_dims(
            state,
            connector,
            i32::from(dm.width),
            i32::from(dm.height),
            Some(dm.refresh_hz),
        ) {
            return Some(mode);
        }
    }
    let mon = state.monitor(connector)?;
    mon.modes
        .iter()
        .find(|m| m.is_preferred || m.is_current)
        .or_else(|| mon.modes.first())
}

// ---------------------------------------------------------------------------
// 4. KDE Plasma / KWin (`kscreen-doctor -j`) Adapter
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct KScreenRoot {
    outputs: Vec<KScreenOutput>,
}

#[derive(Debug, Deserialize)]
struct KScreenOutput {
    id: u32,
    name: String,
    #[serde(default)]
    connected: bool,
    /// Newer versions leave this out for outputs that cannot be switched off.
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    priority: Option<u32>,
    /// Id of the output shown here, 0 when the output shows its own content.
    #[serde(default, rename = "replicationSource")]
    replication_source: Option<i64>,
    #[serde(default = "default_scale_one")]
    scale: f64,
    #[serde(default)]
    rotation: u32,
    #[serde(default)]
    pos: Option<KScreenPos>,
    #[serde(default, rename = "currentModeId")]
    current_mode_id: Option<String>,
    #[serde(default, rename = "preferredModes")]
    preferred_modes: Vec<String>,
    #[serde(default)]
    modes: Vec<KScreenMode>,
}

impl KScreenOutput {
    fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(self.current_mode().is_some())
    }

    fn current_mode(&self) -> Option<&KScreenMode> {
        let id = self.current_mode_id.as_deref()?;
        self.modes.iter().find(|m| m.id == id)
    }

    fn rotation_mask(&self) -> u16 {
        match self.rotation {
            2 | 32 => ROTATION_90_BIT,
            4 | 64 => 4,
            8 | 128 => ROTATION_270_BIT,
            _ => 1,
        }
    }

    fn logical_rect(&self) -> Option<Rect> {
        let mode = self.current_mode()?;
        let (w, h) = effective_dimensions(mode.size.width, mode.size.height, self.rotation_mask());
        let (x, y) = self.pos.as_ref().map_or((0, 0), |p| (p.x, p.y));
        Some(Rect::new(
            x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            logical_scaled(w, self.scale),
            logical_scaled(h, self.scale),
        ))
    }
}

impl KScreenRoot {
    fn mirror_source(&self, output: &KScreenOutput) -> Option<&KScreenOutput> {
        let id = output.replication_source.filter(|id| *id > 0)?;
        self.outputs
            .iter()
            .find(|o| i64::from(o.id) == id && o.id != output.id && o.is_enabled())
    }

    /// Settings that switch off those of `names` that are still on.
    fn off_args<'a>(&'a self, names: &'a [String]) -> impl Iterator<Item = String> + 'a {
        self.outputs
            .iter()
            .filter(|o| o.is_enabled() && names.contains(&o.name))
            .map(|o| format!("output.{}.disable", o.name))
    }

    /// The primary output is the enabled one with the lowest priority. The numbers themselves may
    /// start at 0 or have gaps; Plasma 5 reports a flag instead.
    fn primary(&self) -> Option<&KScreenOutput> {
        let enabled = || {
            self.outputs
                .iter()
                .filter(|o| o.connected && o.is_enabled())
        };
        enabled().find(|o| o.primary).or_else(|| {
            enabled()
                .filter(|o| o.priority.is_some())
                .min_by_key(|o| o.priority)
        })
    }
}

#[derive(Debug, Deserialize)]
struct KScreenPos {
    x: i32,
    y: i32,
}

#[derive(Debug, Deserialize)]
struct KScreenMode {
    id: String,
    #[serde(rename = "refreshRate")]
    refresh_rate: f64,
    size: KScreenSize,
}

#[derive(Debug, Deserialize)]
struct KScreenSize {
    width: u16,
    height: u16,
}

pub fn parse_kscreen_json(raw: &str) -> Result<ScreenTopology> {
    let parsed: KScreenRoot =
        serde_json::from_str(raw).context("Invalid kscreen-doctor -j JSON")?;
    let mut outputs = Vec::with_capacity(parsed.outputs.len());
    let mut max_r = 0i32;
    let mut max_b = 0i32;

    let primary_id = parsed.primary().map(|o| o.id);

    for o in &parsed.outputs {
        let enabled = o.is_enabled();
        let available_modes: Vec<ModeInfo> = o
            .modes
            .iter()
            .enumerate()
            .map(|(i, m)| ModeInfo {
                id: (i as u32) + 1,
                width: m.size.width,
                height: m.size.height,
                refresh_hz: m.refresh_rate,
            })
            .collect();
        let current_mode = o.current_mode_id.as_deref().and_then(|cid| {
            o.modes
                .iter()
                .position(|m| m.id == cid)
                .and_then(|idx| available_modes.get(idx).cloned())
        });
        let preferred_mode = o
            .preferred_modes
            .first()
            .and_then(|pid| {
                o.modes
                    .iter()
                    .position(|m| &m.id == pid)
                    .and_then(|idx| available_modes.get(idx).cloned())
            })
            .or_else(|| available_modes.first().cloned());

        // KWin leaves the position of a mirrored output as it was, but it shows its source.
        let geometry = enabled
            .then(|| parsed.mirror_source(o).unwrap_or(o).logical_rect())
            .flatten();
        if let Some(r) = geometry {
            max_r = max_r.max(r.right());
            max_b = max_b.max(r.bottom());
        }

        outputs.push(OutputInfo {
            id: o.id,
            name: o.name.clone(),
            connected: o.connected,
            is_primary: primary_id == Some(o.id),
            crtc: enabled.then_some(o.id),
            geometry,
            current_mode,
            preferred_mode,
            available_modes,
            available_crtcs: vec![o.id],
            rotation: o.rotation_mask(),
            mm_width: 0,
            mm_height: 0,
        });
    }

    Ok(ScreenTopology {
        screen_width: max_r.clamp(0, i32::from(u16::MAX)) as u16,
        screen_height: max_b.clamp(0, i32::from(u16::MAX)) as u16,
        min_width: 320,
        max_width: 32768,
        min_height: 200,
        max_height: 32768,
        outputs,
    })
}

fn kscreen_json() -> Result<String> {
    let out = Command::new("kscreen-doctor")
        .arg("-j")
        .output()
        .context("Failed to execute kscreen-doctor -j")?;
    let raw = String::from_utf8_lossy(&out.stdout);
    // Plasma 5.27 prints warnings in front of the document.
    match raw.find('{') {
        Some(start) if out.status.success() => Ok(raw[start..].to_string()),
        _ => bail!(
            "kscreen-doctor -j failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

pub fn query_kscreen_topology() -> Result<ScreenTopology> {
    parse_kscreen_json(&kscreen_json()?)
}

/// Whether a call failed because the program is not installed, rather than because it did not work.
pub fn is_missing_tool(err: &anyhow::Error) -> bool {
    err.chain()
        .filter_map(|cause| cause.downcast_ref::<std::io::Error>())
        .any(|io| io.kind() == std::io::ErrorKind::NotFound)
}

/// Checks whether `kscreen-doctor` can read the layout of this session. It has no `--version`.
pub fn has_kscreen_doctor() -> bool {
    query_kscreen_topology().is_ok()
}

/// Whether this `kscreen-doctor` can mirror outputs. Older ones print "Unable to parse arguments",
/// exit with 0 and ignore the whole command line, so the help text is the only reliable source.
pub fn kscreen_doctor_can_mirror() -> bool {
    Command::new("kscreen-doctor")
        .arg("--help")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(".mirror."))
}

fn need_mirroring_kscreen_doctor() -> Result<()> {
    if !kscreen_doctor_can_mirror() {
        bail!(
            "Mirroring is unsupported by the kscreen-doctor of this Plasma version. \
             Use the display settings of Plasma, or a newer Plasma release."
        );
    }
    Ok(())
}

/// Checks whether GNOME Mutter DisplayConfig D-Bus service is reachable on the session bus.
pub fn has_mutter_display_config() -> bool {
    off_runtime(|| {
        zbus::blocking::Connection::session()
            .is_ok_and(|conn| bus_name_has_owner(&conn, "org.gnome.Mutter.DisplayConfig"))
    })
}

fn bus_name_has_owner(conn: &zbus::blocking::Connection, name: &str) -> bool {
    zbus::blocking::fdo::DBusProxy::new(conn).is_ok_and(|bus| {
        name.try_into()
            .is_ok_and(|name| bus.name_has_owner(name).unwrap_or(false))
    })
}

fn kscreen_rotation_keyword(rot: u16) -> &'static str {
    if rot & ROTATION_90_BIT != 0 {
        "left"
    } else if rot & 4 != 0 {
        "inverted"
    } else if rot & ROTATION_270_BIT != 0 {
        "right"
    } else {
        "none"
    }
}

/// Command line that mirrors `mirrored` onto `primary`.
pub fn kscreen_mirror_args(primary: &str, mirrored: &[String]) -> Vec<String> {
    let mut args = vec![
        format!("output.{primary}.enable"),
        format!("output.{primary}.priority.1"),
    ];
    for name in mirrored {
        args.push(format!("output.{name}.enable"));
        args.push(format!("output.{name}.mirror.{primary}"));
    }
    args
}

/// Command line that brings the outputs described by `raw` (`kscreen-doctor -j`) into the planned
/// layout, in which outputs at the same place mirror each other. Empty when nothing has to change.
pub fn kscreen_layout_args(
    raw: &str,
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    switch_off: &[String],
) -> Result<Vec<String>> {
    let root: KScreenRoot = serde_json::from_str(raw).context("Invalid kscreen-doctor -j JSON")?;
    let is_shown = |name: &str| {
        let mut enabled = root.outputs.iter().filter(|o| o.is_enabled());
        enabled.any(|o| {
            root.mirror_source(o)
                .is_some_and(|source| source.name == name)
        })
    };
    let find = |name: &str| root.outputs.iter().find(|o| o.name == name);
    let same_scale = |a: f64, b: f64| (a - b).abs() < 0.01;
    let mut args = Vec::new();
    for (idx, target) in plan.outputs.iter().enumerate() {
        let live = find(&target.name)
            .ok_or_else(|| anyhow!("KWin does not report the output {}", target.name))?;
        let is_mirror = |o: &KScreenOutput| o.replication_source.is_some_and(|id| id > 0);
        let place = Some((i32::from(target.x), i32::from(target.y)));
        let is_at_place = |o: &KScreenOutput| o.pos.as_ref().map(|p| (p.x, p.y)) == place;
        // Mirrored outputs are planned with the size of their source, but KWin leaves them their own
        // scale and position.
        let source = picture_source(plan, target, is_shown, |o| {
            let own = find(&o.name);
            let has_size =
                own.is_some_and(|own| same_scale(own.scale, planned_scale(topology, o, own.scale)));
            (!has_size, !own.is_some_and(is_at_place))
        });
        let mirrors = source.name != target.name;
        let mut set = |setting: String| args.push(format!("output.{}.{setting}", target.name));
        if !live.is_enabled() {
            set("enable".into());
        }
        // Only sent when it is needed: versions that cannot mirror drop the whole command over it.
        if mirrors {
            let shown = root.mirror_source(live).map(|o| o.name.as_str());
            // Two outputs that merely lie on top of each other are left as they are.
            let mut both = root.outputs.iter().filter(|o| {
                (o.name == target.name || o.name == source.name)
                    && (o.is_enabled() && !is_mirror(o) && is_at_place(o))
            });
            if shown != Some(&source.name) && both.nth(1).is_none() {
                set(format!("mirror.{}", source.name));
            }
        } else {
            if is_mirror(live) {
                set("mirror.none".into());
            }
            if !is_at_place(live) {
                set(format!("position.{},{}", target.x, target.y));
            }
        }
        if live.rotation_mask() != target.rotation {
            set(format!(
                "rotation.{}",
                kscreen_rotation_keyword(target.rotation)
            ));
        }
        // Resolve the real KScreen string mode id by size and refresh rate: ids in `topology` are
        // positions in the mode list.
        if let Some(wanted) = planned_mode(topology, target) {
            let mode = live
                .modes
                .iter()
                .filter(|m| (m.size.width, m.size.height) == (wanted.width, wanted.height))
                .min_by(|a, b| {
                    (a.refresh_rate - wanted.refresh_hz)
                        .abs()
                        .total_cmp(&(b.refresh_rate - wanted.refresh_hz).abs())
                });
            if let Some(mode) = mode {
                if live.current_mode().map(|m| &m.id) != Some(&mode.id) {
                    set(format!("mode.{}", mode.id));
                }
            }
        }
        let scale = planned_scale(topology, target, live.scale);
        // The plan has the size of the source for an output that mirrors.
        if !mirrors && !same_scale(live.scale, scale) {
            set(format!("scale.{scale:.4}"));
        }
        let is_primary =
            plan.primary_output_id == target.output_id || (plan.primary_output_id == 0 && idx == 0);
        if is_primary && root.primary().map(|o| o.id) != Some(live.id) {
            set("priority.1".into());
        }
    }
    args.extend(root.off_args(switch_off));
    Ok(args)
}

/// Applies a layout in which outputs at the same place mirror each other. `switch_off` names outputs
/// that have to be disabled.
///
/// The exit code of `kscreen-doctor` proves nothing: it is 0 even for arguments it cannot parse and
/// for outputs or modes that do not exist. The caller has to read the layout back.
pub fn apply_kscreen_layout(
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    switch_off: &[String],
) -> Result<bool> {
    let args = kscreen_layout_args(&kscreen_json()?, topology, plan, switch_off)?;
    let is_mirror = |arg: &String| arg.contains(".mirror.") && !arg.ends_with(".none");
    if args.iter().any(is_mirror) {
        need_mirroring_kscreen_doctor()?;
    }
    run_kscreen_doctor(&args)
}

/// Mirrors through `kscreen-doctor`; the caller has to read the layout back. `switch_off` names
/// outputs that have to be disabled.
pub fn apply_kscreen_mirror(
    primary: &str,
    mirrored: &[String],
    switch_off: &[String],
) -> Result<bool> {
    if primary.is_empty() || mirrored.is_empty() {
        return Ok(false);
    }
    need_mirroring_kscreen_doctor()?;
    let root: KScreenRoot =
        serde_json::from_str(&kscreen_json()?).context("Invalid kscreen-doctor -j JSON")?;
    let satisfied = mirrored.iter().all(|name| {
        root.outputs.iter().any(|o| {
            &o.name == name
                && o.is_enabled()
                && root.mirror_source(o).is_some_and(|m| m.name == primary)
        })
    });
    let mut args = if satisfied {
        Vec::new()
    } else {
        kscreen_mirror_args(primary, mirrored)
    };
    args.extend(root.off_args(switch_off));
    run_kscreen_doctor(&args)
}

fn run_kscreen_doctor(args: &[String]) -> Result<bool> {
    if args.is_empty() {
        return Ok(false);
    }
    let out = Command::new("kscreen-doctor")
        .args(args)
        .output()
        .context("Failed to execute kscreen-doctor")?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() || said.contains("Unable to parse arguments") {
        bail!("kscreen-doctor {} failed: {}", args.join(" "), said.trim());
    }
    Ok(true)
}

// ===========================================================================
// 5. Optional GNOME Shell Extension Bridge (`tr.perdeon.GnomeCurtain`)
// ===========================================================================

pub const GNOME_CURTAIN_BUS_NAME: &str = "tr.perdeon.GnomeCurtain";
pub const GNOME_CURTAIN_OBJECT_PATH: &str = "/tr/perdeon/GnomeCurtain";
pub const GNOME_CURTAIN_INTERFACE: &str = "tr.perdeon.GnomeCurtain";
/// Version of the extension that comes with this program.
pub const GNOME_CURTAIN_VERSION: &str = "1.4";

pub(super) fn curtain_proxy(
    conn: &zbus::blocking::Connection,
) -> Result<zbus::blocking::Proxy<'static>> {
    Ok(zbus::blocking::Proxy::new(
        conn,
        GNOME_CURTAIN_BUS_NAME,
        GNOME_CURTAIN_OBJECT_PATH,
        GNOME_CURTAIN_INTERFACE,
    )?)
}

/// Version of the extension that answers on this connection.
fn curtain_extension_version(conn: &zbus::blocking::Connection) -> Option<String> {
    if !bus_name_has_owner(conn, GNOME_CURTAIN_BUS_NAME) {
        return None;
    }
    let version: String = curtain_proxy(conn).ok()?.call("Ping", &()).ok()?;
    Some(version).filter(|v| !v.trim().is_empty())
}

/// Whether an extension is older than the one that comes with this program. An old one still shows
/// posters, but before 1.3 windows could stay behind them, and before 1.2 two running instances
/// removed each other's.
pub fn is_outdated_curtain_extension(version: &str) -> bool {
    let numbers = |version: &str| -> Vec<u32> {
        let parts = version.trim().split('.');
        parts.map_while(|part| part.parse().ok()).collect()
    };
    numbers(version) < numbers(GNOME_CURTAIN_VERSION)
}

/// Checks whether the optional Perdeon GNOME Shell extension (`perdeon-curtain@perdeon.dev`)
/// is installed, enabled, and answering on the current user's session D-Bus.
pub fn has_gnome_curtain_extension() -> bool {
    gnome_curtain_extension_version().is_some()
}

/// Version of the running extension, `None` if there is none.
pub fn gnome_curtain_extension_version() -> Option<String> {
    off_runtime(|| {
        let conn = zbus::blocking::Connection::session().ok()?;
        curtain_extension_version(&conn)
    })
}

/// D-Bus client for the optional GNOME Shell curtain extension (`tr.perdeon.GnomeCurtain`).
///
/// Renders composed posters into private `0600` files inside
/// `$XDG_RUNTIME_DIR/perdeon/gnome-curtains/<process id>/` and instructs the official GNOME Shell
/// extension to position non-focusing `St.Widget` curtains.
///
/// The extension may appear and disappear at any time (it is switched off while the screen is
/// locked, for example), so the client only depends on the session bus.
pub struct GnomeCurtainClient {
    conn: zbus::blocking::Connection,
    cache_dir: PathBuf,
    /// Curtains the extension has confirmed, by connector.
    shown: BTreeMap<String, GnomeCurtain>,
    streams: BTreeMap<String, String>,
    frames: Option<super::motion::Frames>,
    /// Whether curtains a crashed daemon may have left behind were removed.
    cleaned: bool,
    /// The picture each connector had last, which GNOME Shell may still have in memory.
    pictures: BTreeMap<String, (u32, u32, ArtworkSignature)>,
    /// Connectors whose picture has changed since, and when their curtain was set. GNOME Shell
    /// notices a change only while a curtain shows the picture, so it is written once more then.
    write_again: BTreeMap<String, Instant>,
    /// Whether the user was told about an old extension. It stays loaded until they sign out.
    version_checked: bool,
}

/// By then GNOME Shell has drawn a new curtain. A tenth of it was always enough, even without a GPU.
const CURTAIN_IS_UP: Duration = Duration::from_millis(500);

#[derive(PartialEq)]
struct GnomeCurtain {
    motion: Option<ArtworkSignature>,
    rect: Rect,
    strict: bool,
    color: String,
    artwork: Option<ArtworkSignature>,
}

impl GnomeCurtainClient {
    pub fn connect() -> Result<Self> {
        let conn = off_runtime(zbus::blocking::Connection::session)
            .context("Session D-Bus unavailable for GNOME curtain bridge")?;
        let base_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(crate::state::default_state_dir);
        // Every instance has a directory of its own, so that none removes the pictures of another.
        let shared_dir = base_dir.join("perdeon").join("gnome-curtains");
        remove_dirs_of_dead_processes(&shared_dir);
        let cache_dir = shared_dir.join(std::process::id().to_string());

        Ok(Self {
            conn,
            cache_dir,
            shown: BTreeMap::new(),
            streams: BTreeMap::new(),
            frames: None,
            cleaned: false,
            pictures: BTreeMap::new(),
            write_again: BTreeMap::new(),
            version_checked: false,
        })
    }

    /// Whether the extension is enabled right now.
    pub fn is_available(&self) -> bool {
        off_runtime(|| curtain_extension_version(&self.conn).is_some())
    }

    pub fn active_outputs(&self) -> Vec<String> {
        self.shown.keys().cloned().collect()
    }

    pub(super) fn streaming(&self) -> bool {
        !self.shown.is_empty()
            && self
                .shown
                .keys()
                .all(|name| self.streams.contains_key(name))
    }

    pub(super) fn present(&mut self, frame: ComposedPoster) -> Result<()> {
        let streams: Vec<_> = self
            .shown
            .iter()
            .filter_map(|(name, curtain)| {
                ((
                    u32::from(curtain.rect.width),
                    u32::from(curtain.rect.height),
                ) == (frame.width, frame.height)
                    && curtain.motion.as_ref() == Some(&frame.signature))
                .then(|| self.streams.get(name).cloned())
                .flatten()
            })
            .collect();
        if streams.is_empty() {
            return Ok(());
        }
        if self.frames.is_none() {
            self.frames = Some(super::motion::Frames::new(self.conn.clone())?);
        }
        if let Some(frames) = &self.frames {
            if let Err(err) = frames.submit(streams, frame) {
                self.frames = None;
                self.streams.clear();
                return Err(err);
            }
        }
        Ok(())
    }

    /// Forgets curtains the extension has removed itself, for example with their monitor.
    pub fn refresh(&mut self) {
        if self.shown.is_empty() {
            return;
        }
        let active: Vec<String> = off_runtime(|| {
            curtain_proxy(&self.conn)
                .and_then(|ext| Ok(ext.call("ActiveConnectors", &())?))
                .unwrap_or_default()
        });
        self.shown.retain(|name, _| active.contains(name));
        self.streams.retain(|name, _| active.contains(name));
        if self.streams.is_empty() {
            self.frames = None;
        }
    }

    pub fn sync_targets(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        composed_cache: &HashMap<(u16, u16), ComposedPoster>,
    ) -> Result<()> {
        if targets.is_empty() {
            self.clear_all();
            return Ok(());
        }
        off_runtime(|| {
            if let Err(err) = self.show(targets, poster_cfg, composed_cache) {
                self.shown.clear(); // the extension is gone and its curtains with it
                return Err(err);
            }
            require_all_covered(targets, &self.active_outputs())
        })
    }

    fn show(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        composed_cache: &HashMap<(u16, u16), ComposedPoster>,
    ) -> Result<()> {
        let ext = curtain_proxy(&self.conn)?;
        // Asking first keeps the periodic refresh cheap and notices an extension that was restarted.
        let active: Vec<String> = ext
            .call("ActiveConnectors", &())
            .context("GNOME Shell extension tr.perdeon.GnomeCurtain did not respond")?;
        self.shown.retain(|name, _| active.contains(name));
        self.streams
            .retain(|name, _| active.contains(name) && poster_cfg.is_video());
        if self.streams.is_empty() {
            self.frames = None;
        }
        if !std::mem::replace(&mut self.version_checked, true) {
            let version = curtain_extension_version(&self.conn);
            if let Some(version) = version.filter(|v| is_outdated_curtain_extension(v)) {
                warn!(
                    version,
                    needed = GNOME_CURTAIN_VERSION,
                    "The Perdeon GNOME Shell extension is outdated. Copy its files again, then sign out and back in"
                );
            }
        }
        let stale = active
            .iter()
            .any(|name| !targets.iter().any(|(target, _)| target == name));
        if stale || !self.cleaned {
            let _: bool = ext.call("ClearCurtains", &())?;
            self.shown.clear();
            self.streams.clear();
            self.frames = None;
            self.cleaned = true;
        }

        let signature = ArtworkSignature::capture(poster_cfg);
        for (name, rect) in targets {
            let composed = composed_cache
                .get(&(rect.width, rect.height))
                .filter(|c| c.signature == signature && !c.rgba().is_empty());
            let wanted = GnomeCurtain {
                motion: poster_cfg.is_video().then(|| signature.clone()),
                rect: *rect,
                strict: poster_cfg.protection_mode == ProtectionMode::Strict,
                color: poster_cfg.background_color.to_string(),
                artwork: composed.map(|c| c.signature.clone()),
            };
            if let Some(shown) = self.shown.get(name) {
                let awaits_artwork = composed.is_none()
                    && shown.motion == wanted.motion
                    && (shown.rect, shown.strict) == (wanted.rect, wanted.strict);
                if shown == &wanted || awaits_artwork {
                    let set_at = self.write_again.get(name);
                    if composed.is_some() && set_at.is_some_and(|at| at.elapsed() >= CURTAIN_IS_UP)
                    {
                        let (picture, new) = self.picture_paths(name);
                        std::fs::copy(&picture, &new)?;
                        std::fs::rename(&new, &picture)?;
                        self.write_again.remove(name);
                    }
                    continue;
                }
            }
            let image = match composed {
                Some(poster) => {
                    let picture = (poster.width, poster.height, poster.signature.clone());
                    let before = self.pictures.insert(name.clone(), picture.clone());
                    if before.is_some_and(|before| before != picture) {
                        self.write_again.insert(name.clone(), Instant::now());
                    }
                    self.write_curtain_image(name, poster)?
                }
                None => String::new(),
            };
            self.streams.remove(name);
            let ok: bool = ext.call(
                "SetCurtain",
                &(
                    name.as_str(),
                    i32::from(rect.x),
                    i32::from(rect.y),
                    i32::from(rect.width),
                    i32::from(rect.height),
                    wanted.color.as_str(),
                    image.as_str(),
                    wanted.strict,
                ),
            )?;
            if ok {
                if wanted.motion.is_some() {
                    // Older extensions still receive a composed first frame as a PNG.
                    if let Ok(token) = ext.call::<_, _, String>("BeginMotion", &(name.as_str(),)) {
                        if !token.is_empty() {
                            self.streams.insert(name.clone(), token);
                        }
                    }
                }
                if let Some(set_at) = self.write_again.get_mut(name) {
                    *set_at = Instant::now();
                }
                self.shown.insert(name.clone(), wanted);
            } else {
                self.shown.remove(name);
            }
        }
        Ok(())
    }

    /// The picture of a connector, and the name it has until it is complete.
    fn picture_paths(&self, name: &str) -> (PathBuf, PathBuf) {
        let safe_stem: String = name
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c,
                _ => '_',
            })
            .collect();
        let png_path = self.cache_dir.join(format!("curtain-{safe_stem}.png"));
        let tmp_path = self.cache_dir.join(format!(".curtain-{safe_stem}.png.tmp"));
        (png_path, tmp_path)
    }

    fn write_curtain_image(&self, name: &str, poster: &ComposedPoster) -> Result<String> {
        std::fs::create_dir_all(&self.cache_dir)?;
        let (png_path, tmp_path) = self.picture_paths(name);
        let image = image::RgbaImage::from_raw(poster.width, poster.height, poster.rgba().to_vec())
            .ok_or_else(|| anyhow!("Composed poster has the wrong size"))?;
        image.save_with_format(&tmp_path, image::ImageFormat::Png)?;
        std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&tmp_path, &png_path)?;
        Ok(png_path.display().to_string())
    }

    /// Removes the curtains and their pictures. The folder stays: GNOME Shell watches it to notice
    /// changed pictures, and takes seconds to find it again after it was gone.
    pub fn clear_all(&mut self) {
        self.frames = None;
        self.streams.clear();
        off_runtime(|| {
            if let Ok(ext) = curtain_proxy(&self.conn) {
                self.cleaned |= ext.call::<_, _, bool>("ClearCurtains", &()).is_ok();
            }
        });
        remove_pictures(&self.cache_dir);
        self.shown.clear();
    }

    /// Leaves nothing behind when the daemon ends.
    pub fn remove_folder(&self) {
        remove_picture_dir(&self.cache_dir);
    }
}

fn remove_pictures(dir: &Path) {
    for picture in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(picture.path());
    }
}

fn remove_picture_dir(dir: &Path) {
    remove_pictures(dir);
    let _ = std::fs::remove_dir(dir);
}

/// A daemon that was killed leaves its pictures behind.
fn remove_dirs_of_dead_processes(shared_dir: &Path) {
    for entry in std::fs::read_dir(shared_dir)
        .into_iter()
        .flatten()
        .flatten()
    {
        let owner = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok());
        if owner.is_some_and(|pid| !Path::new("/proc").join(pid.to_string()).exists()) {
            remove_picture_dir(&entry.path());
        }
    }
}
