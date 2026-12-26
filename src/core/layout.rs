use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::config::{Config, MirrorConfig, Placement, PosterOutputsSpec, RestoreMode};
use crate::core::types::{
    effective_dimensions, logical_dimensions, scale_factor, DisplaySnapshot, LayoutPlan, ModeInfo,
    OutputInfo, OutputPlan, OutputSnapshot, Rect, ScreenTopology,
};

#[derive(Debug, Error)]
pub enum LayoutError {
    #[error("Bağlı hiçbir monitör bulunamadı")]
    NoConnectedOutputs,

    #[error("Yapılandırılan birincil monitör bulunamadı veya bağlı değil: {0}")]
    PrimaryNotFound(String),

    #[error("Birincil monitörün ({0}) etkin bir modu yok")]
    PrimaryInactive(String),

    #[error("{output} için uygun bir çözünürlük/mod bulunamadı")]
    NoSuitableMode { output: String },

    #[error("{output} için kullanılabilir boş CRTC bulunamadı")]
    NoAvailableCrtc { output: String },

    #[error(
        "Ekran boyutu ({width}x{height}) donanım sınırlarını aşıyor (en fazla {max_w}x{max_h})"
    )]
    ScreenSizeOutOfRange {
        width: u16,
        height: u16,
        max_w: u16,
        max_h: u16,
    },
}

/// Platform-independent resolved display roles.
#[derive(Debug, Clone)]
pub struct MonitorRoles {
    pub primary: OutputInfo,
    pub extra_working_outputs: Vec<OutputInfo>,
    pub poster_outputs: Vec<OutputInfo>,
    pub missing_configured_posters: Vec<String>,
}

impl MonitorRoles {
    pub fn allowed_pointer_rects(&self) -> Vec<Rect> {
        let mut rects = Vec::new();
        if let Some(g) = self.primary.geometry {
            rects.push(g);
        }
        for out in &self.extra_working_outputs {
            if let Some(g) = out.geometry {
                rects.push(g);
            }
        }
        rects
    }

    /// The area of the primary, or of another working output while the primary is off.
    pub fn main_area(&self) -> Option<Rect> {
        self.allowed_pointer_rects().first().copied()
    }

    pub fn poster_rects(&self) -> Vec<Rect> {
        self.poster_outputs
            .iter()
            .filter_map(|o| o.geometry)
            .collect()
    }

    /// Poster outputs that may be covered: switched on and not showing any part of the working area.
    /// While no working output is on there are none, because they are all the user has left to look
    /// at.
    pub fn poster_targets(&self) -> Vec<(String, Rect)> {
        if self.main_area().is_none() {
            return Vec::new();
        }
        self.poster_outputs
            .iter()
            .filter_map(|o| o.geometry.map(|g| (o.name.clone(), g)))
            .filter(|(_, area)| !self.covers_working_area(*area))
            .collect()
    }

    /// Whether `rect` shows part of the desktop the user works on, so nothing may be drawn there.
    pub fn covers_working_area(&self, rect: Rect) -> bool {
        self.allowed_pointer_rects()
            .iter()
            .any(|w| w.overlaps(rect))
    }
}

pub fn resolve_roles(
    topology: &ScreenTopology,
    config: &Config,
) -> Result<MonitorRoles, LayoutError> {
    resolve_roles_keeping_primary(topology, config, None)
}

pub fn is_laptop_panel(name: &str) -> bool {
    name.starts_with("eDP") || name.starts_with("LVDS")
}

/// Like [`resolve_roles`], but with `primary = "auto"` the output named `known_primary` keeps its
/// role while it is switched on. Several platforms can only guess the primary from positions, and
/// that guess is meaningless while outputs are mirrored or have just been moved.
pub fn resolve_roles_keeping_primary(
    topology: &ScreenTopology,
    config: &Config,
    known_primary: Option<&str>,
) -> Result<MonitorRoles, LayoutError> {
    let connected: Vec<&OutputInfo> = topology.outputs.iter().filter(|o| o.connected).collect();
    if connected.is_empty() {
        return Err(LayoutError::NoConnectedOutputs);
    }

    let primary = if config.general.primary.eq_ignore_ascii_case("auto") {
        // A closed laptop panel stays connected. Choosing it would put the poster on the only
        // screen the user can see.
        let active: Vec<&OutputInfo> = connected
            .iter()
            .copied()
            .filter(|o| o.geometry.is_some())
            .collect();
        let candidates = if active.is_empty() {
            &connected
        } else {
            &active
        };
        // An output the user named for the poster is not the main one, whatever else suggests it,
        // unless it is the only one that is on.
        let unnamed: Vec<&OutputInfo> = match &config.general.poster_outputs {
            PosterOutputsSpec::Auto => Vec::new(),
            PosterOutputsSpec::Outputs(names) => candidates
                .iter()
                .copied()
                .filter(|o| !names.contains(&o.name))
                .collect(),
        };
        let candidates = if unnamed.is_empty() {
            candidates
        } else {
            &unnamed
        };
        candidates
            .iter()
            .find(|o| known_primary == Some(o.name.as_str()))
            .or_else(|| candidates.iter().find(|o| o.is_primary))
            .or_else(|| candidates.iter().find(|o| is_laptop_panel(&o.name)))
            .or_else(|| {
                candidates
                    .iter()
                    .find(|o| o.geometry.is_some_and(|g| g.x == 0 && g.y == 0))
            })
            .or_else(|| candidates.first())
            .copied()
            .ok_or(LayoutError::NoConnectedOutputs)?
            .clone()
    } else {
        connected
            .iter()
            .find(|o| o.name == config.general.primary)
            .copied()
            .ok_or_else(|| LayoutError::PrimaryNotFound(config.general.primary.clone()))?
            .clone()
    };

    let mut poster_outputs = Vec::new();
    let mut missing_configured_posters = Vec::new();

    match &config.general.poster_outputs {
        PosterOutputsSpec::Auto => {
            for out in &connected {
                if out.name != primary.name {
                    poster_outputs.push((*out).clone());
                }
            }
        }
        PosterOutputsSpec::Outputs(names) => {
            for wanted in names {
                if wanted == &primary.name {
                    continue;
                }
                if let Some(found) = connected.iter().find(|o| &o.name == wanted) {
                    if !poster_outputs.iter().any(|p| p.name == found.name) {
                        poster_outputs.push((*found).clone());
                    }
                } else {
                    missing_configured_posters.push(wanted.clone());
                }
            }
        }
    }

    let poster_names: HashSet<&str> = poster_outputs.iter().map(|o| o.name.as_str()).collect();
    let extra_working_outputs = connected
        .iter()
        .filter(|o| o.name != primary.name && !poster_names.contains(o.name.as_str()))
        .map(|o| (*o).clone())
        .collect();

    Ok(MonitorRoles {
        primary,
        extra_working_outputs,
        poster_outputs,
        missing_configured_posters,
    })
}

pub fn select_max_mode(output: &OutputInfo, max_refresh: f64) -> Option<ModeInfo> {
    if output.available_modes.is_empty() {
        return output
            .preferred_mode
            .clone()
            .or_else(|| output.current_mode.clone());
    }

    let refresh_cap = max_refresh + 0.5;
    let within_cap: Vec<&ModeInfo> = output
        .available_modes
        .iter()
        .filter(|m| m.refresh_hz <= refresh_cap)
        .collect();

    if !within_cap.is_empty() {
        return within_cap
            .into_iter()
            .max_by(|a, b| {
                a.pixel_count()
                    .cmp(&b.pixel_count())
                    .then_with(|| a.width.cmp(&b.width))
                    .then_with(|| a.refresh_hz.total_cmp(&b.refresh_hz))
            })
            .cloned();
    }

    output
        .available_modes
        .iter()
        .max_by(|a, b| {
            a.pixel_count()
                .cmp(&b.pixel_count())
                .then_with(|| a.width.cmp(&b.width))
                .then_with(|| b.refresh_hz.total_cmp(&a.refresh_hz))
        })
        .cloned()
}

pub fn select_mirror_mode(output: &OutputInfo, primary_mode: &ModeInfo) -> Option<ModeInfo> {
    let exact: Vec<&ModeInfo> = output
        .available_modes
        .iter()
        .filter(|m| m.width == primary_mode.width && m.height == primary_mode.height)
        .collect();

    if !exact.is_empty() {
        return exact
            .into_iter()
            .min_by(|a, b| {
                let da = (a.refresh_hz - primary_mode.refresh_hz).abs();
                let db = (b.refresh_hz - primary_mode.refresh_hz).abs();
                da.total_cmp(&db)
            })
            .cloned();
    }

    let target_aspect = f64::from(primary_mode.width) / f64::from(primary_mode.height.max(1));
    output
        .available_modes
        .iter()
        .min_by(|a, b| {
            let da = (a.width as i64 - primary_mode.width as i64).abs()
                + (a.height as i64 - primary_mode.height as i64).abs();
            let db = (b.width as i64 - primary_mode.width as i64).abs()
                + (b.height as i64 - primary_mode.height as i64).abs();
            let aspect_a = (f64::from(a.width) / f64::from(a.height.max(1)) - target_aspect).abs();
            let aspect_b = (f64::from(b.width) / f64::from(b.height.max(1)) - target_aspect).abs();
            let score_a = da as f64 + aspect_a * 2000.0;
            let score_b = db as f64 + aspect_b * 2000.0;
            score_a.total_cmp(&score_b)
        })
        .cloned()
        .or_else(|| output.current_mode.clone())
}

pub fn select_restore_mode(
    output: &OutputInfo,
    restore_mode: &RestoreMode,
    max_refresh: f64,
    snapshot: Option<&DisplaySnapshot>,
) -> Option<ModeInfo> {
    match restore_mode {
        RestoreMode::Snapshot => {
            if let Some(snap) = snapshot.and_then(|s| s.find(&output.name)) {
                let physical = snap.physical_size();
                let same_size = |m: &ModeInfo| (m.width, m.height) == physical;
                if let Some(exact_id) = output
                    .available_modes
                    .iter()
                    .find(|m| m.id == snap.mode_id && same_size(m))
                {
                    return Some(exact_id.clone());
                }
                let by_dims: Vec<&ModeInfo> = output
                    .available_modes
                    .iter()
                    .filter(|m| same_size(m))
                    .collect();
                if !by_dims.is_empty() {
                    return by_dims
                        .into_iter()
                        .min_by(|a, b| {
                            (a.refresh_hz - snap.refresh_hz)
                                .abs()
                                .total_cmp(&(b.refresh_hz - snap.refresh_hz).abs())
                        })
                        .cloned();
                }
                // Custom modes are not always listed. One that is running must not be given up.
                if let Some(running) = output.current_mode.as_ref().filter(|m| same_size(m)) {
                    return Some(running.clone());
                }
            }
            // Nothing usable recorded: the panel's own preferred mode beats the largest one.
            output
                .preferred_mode
                .clone()
                .filter(|m| m.refresh_hz <= max_refresh + 0.5)
                .or_else(|| select_max_mode(output, max_refresh))
        }
        RestoreMode::Max => select_max_mode(output, max_refresh),
        RestoreMode::Explicit {
            width,
            height,
            refresh,
        } => {
            let matching: Vec<&ModeInfo> = output
                .available_modes
                .iter()
                .filter(|m| m.width == *width && m.height == *height)
                .collect();
            if matching.is_empty() {
                return select_max_mode(output, max_refresh);
            }
            if let Some(target_hz) = refresh {
                matching
                    .into_iter()
                    .min_by(|a, b| {
                        (a.refresh_hz - target_hz)
                            .abs()
                            .total_cmp(&(b.refresh_hz - target_hz).abs())
                    })
                    .cloned()
            } else {
                let cap = max_refresh + 0.5;
                matching
                    .iter()
                    .copied()
                    .filter(|m| m.refresh_hz <= cap)
                    .max_by(|a, b| a.refresh_hz.total_cmp(&b.refresh_hz))
                    .or_else(|| {
                        matching
                            .into_iter()
                            .max_by(|a, b| a.refresh_hz.total_cmp(&b.refresh_hz))
                    })
                    .cloned()
            }
        }
    }
}

/// CRTC for every output of a plan, by output id. Running outputs keep theirs: giving it to another
/// one would blank them for no reason, and leave them dark if a later step of the change is refused.
/// Outputs for which none is left are missing from the result.
fn assign_crtcs(topology: &ScreenTopology, outputs: &[&OutputInfo]) -> HashMap<u32, u32> {
    let mut assigned: HashMap<u32, u32> = HashMap::new();
    let mut taken: HashSet<u32> = HashSet::new();
    for output in outputs {
        if let Some(own) = output.crtc.filter(|c| *c != 0 && taken.insert(*c)) {
            assigned.insert(output.id, own);
        }
    }
    // In use by an output outside the plan. That one is switched off, but first come the idle ones.
    let running: HashSet<u32> = topology
        .outputs
        .iter()
        .filter(|o| o.geometry.is_some())
        .filter_map(|o| o.crtc)
        .collect();
    for output in outputs {
        if assigned.contains_key(&output.id) {
            continue;
        }
        let usable = |o: &OutputInfo, taken: &HashSet<u32>| {
            let mut free = o.available_crtcs.clone();
            free.retain(|c| *c != 0 && !taken.contains(c));
            let idle = free.iter().find(|c| !running.contains(c)).copied();
            idle.or(free.first().copied())
        };
        let found = usable(output, &taken).or_else(|| {
            // Not every output can use every CRTC. Another one may be able to make room.
            outputs.iter().find_map(|holder| {
                let held = *assigned.get(&holder.id)?;
                let other =
                    usable(holder, &taken).filter(|_| output.available_crtcs.contains(&held))?;
                assigned.insert(holder.id, other);
                taken.insert(other);
                Some(held)
            })
        });
        // Non-RandR platforms (Wayland/Windows/macOS) assign synthetic CRTC IDs == output.id.
        let synthetic = Some(output.id).filter(|id| output.available_crtcs.is_empty() && *id != 0);
        if let Some(crtc) = found.or(synthetic) {
            taken.insert(crtc);
            assigned.insert(output.id, crtc);
        }
    }
    assigned
}

fn crtc_of(crtcs: &HashMap<u32, u32>, output: &OutputInfo) -> Result<u32, LayoutError> {
    crtcs
        .get(&output.id)
        .copied()
        .ok_or_else(|| LayoutError::NoAvailableCrtc {
            output: output.name.clone(),
        })
}

/// Returns `true` when at least one active poster output shows part of the user's working area.
/// Sizes may differ: outputs without a common mode are mirrored at different sizes, and a curtain
/// drawn there would still cover the primary's content.
pub fn is_currently_mirrored(roles: &MonitorRoles) -> bool {
    roles
        .poster_rects()
        .iter()
        .any(|r| roles.covers_working_area(*r))
}

fn shares_origin(output: &OutputInfo, primary: &OutputInfo) -> bool {
    match (output.geometry, primary.geometry) {
        (Some(o), Some(p)) => o.x == p.x && o.y == p.y,
        _ => false,
    }
}

/// Desktop scale factor an active output is using right now (`1.0` when it is off).
fn live_scale(output: &OutputInfo) -> f64 {
    match (output.geometry, &output.current_mode) {
        (Some(geom), Some(mode)) => {
            let (physical, _) = effective_dimensions(mode.width, mode.height, output.rotation);
            scale_factor(physical, geom.width)
        }
        _ => 1.0,
    }
}

/// The outputs a plan for `roles` programs, the most important ones first.
fn planned_outputs(roles: &MonitorRoles) -> Vec<&OutputInfo> {
    let extras = roles.extra_working_outputs.iter();
    std::iter::once(&roles.primary)
        .chain(extras.filter(|o| o.geometry.is_some()))
        .chain(&roles.poster_outputs)
        .collect()
}

pub fn plan_mirror_layout(
    topology: &ScreenTopology,
    roles: &MonitorRoles,
) -> Result<LayoutPlan, LayoutError> {
    plan_mirror_layout_with_origin(topology, roles, false)
}

/// Plans the mirrored layout; see [`plan_poster_layout_with_origin`] for `negative_origin`.
pub fn plan_mirror_layout_with_origin(
    topology: &ScreenTopology,
    roles: &MonitorRoles,
    negative_origin: bool,
) -> Result<LayoutPlan, LayoutError> {
    let primary = &roles.primary;
    let primary_mode = primary
        .current_mode
        .clone()
        .or_else(|| primary.preferred_mode.clone())
        .ok_or_else(|| LayoutError::PrimaryInactive(primary.name.clone()))?;

    let (p_eff_w, p_eff_h) = logical_dimensions(
        primary_mode.width,
        primary_mode.height,
        primary.rotation,
        live_scale(primary),
    );
    let p_x = primary.geometry.map_or(0, |g| g.x);
    let p_y = primary.geometry.map_or(0, |g| g.y);

    let crtcs = assign_crtcs(topology, &planned_outputs(roles));
    let primary_crtc = crtc_of(&crtcs, primary)?;

    let mut raw_planned =
        Vec::with_capacity(1 + roles.extra_working_outputs.len() + roles.poster_outputs.len());

    let (primary_x, primary_y) = if roles.extra_working_outputs.is_empty() {
        (0, 0)
    } else {
        (p_x, p_y)
    };

    raw_planned.push(OutputPlan {
        output_id: primary.id,
        name: primary.name.clone(),
        crtc: primary_crtc,
        x: primary_x,
        y: primary_y,
        mode_id: primary_mode.id,
        width: p_eff_w,
        height: p_eff_h,
        rotation: primary.rotation,
        is_primary: true,
    });

    for extra in &roles.extra_working_outputs {
        if let (Some(geom), Some(mode)) = (extra.geometry, &extra.current_mode) {
            if let Ok(crtc) = crtc_of(&crtcs, extra) {
                let (ew, eh) =
                    logical_dimensions(mode.width, mode.height, extra.rotation, live_scale(extra));
                raw_planned.push(OutputPlan {
                    output_id: extra.id,
                    name: extra.name.clone(),
                    crtc,
                    x: geom.x,
                    y: geom.y,
                    mode_id: mode.id,
                    width: ew,
                    height: eh,
                    rotation: extra.rotation,
                    is_primary: false,
                });
            }
        }
    }

    for poster in &roles.poster_outputs {
        let mode = select_mirror_mode(poster, &primary_mode).ok_or_else(|| {
            LayoutError::NoSuitableMode {
                output: poster.name.clone(),
            }
        })?;
        let crtc = crtc_of(&crtcs, poster)?;
        let mirror_rot = primary.rotation;
        let (eff_w, eff_h) = effective_dimensions(mode.width, mode.height, mirror_rot);
        raw_planned.push(OutputPlan {
            output_id: poster.id,
            name: poster.name.clone(),
            crtc,
            x: primary_x,
            y: primary_y,
            mode_id: mode.id,
            width: eff_w,
            height: eff_h,
            rotation: mirror_rot,
            is_primary: false,
        });
    }

    if !negative_origin {
        normalize_origin(&mut raw_planned);
    }
    finalize_plan(topology, primary.id, raw_planned)
}

pub fn plan_poster_layout(
    topology: &ScreenTopology,
    roles: &MonitorRoles,
    mirror_cfg: &MirrorConfig,
    snapshot: Option<&DisplaySnapshot>,
) -> Result<LayoutPlan, LayoutError> {
    plan_poster_layout_with_origin(topology, roles, mirror_cfg, snapshot, false)
}

/// Plans the extended layout. `restore_mode` decides about the modes of the poster outputs only;
/// positions and rotations are the recorded ones whatever it says, and `placement` is for outputs
/// nothing is recorded about. `negative_origin` states that the display server accepts outputs left
/// of or above `(0, 0)`; everywhere else the whole layout is moved so it starts at `(0, 0)`.
pub fn plan_poster_layout_with_origin(
    topology: &ScreenTopology,
    roles: &MonitorRoles,
    mirror_cfg: &MirrorConfig,
    snapshot: Option<&DisplaySnapshot>,
    negative_origin: bool,
) -> Result<LayoutPlan, LayoutError> {
    let primary = &roles.primary;
    // Mirroring may have moved the primary itself to a common mode, so its recorded mode wins.
    let primary_snap = snapshot.and_then(|s| s.find(&primary.name));
    let primary_mode = primary_snap
        .and_then(|snap| {
            primary
                .available_modes
                .iter()
                .filter(|m| (m.width, m.height) == snap.physical_size())
                .min_by(|a, b| {
                    (a.refresh_hz - snap.refresh_hz)
                        .abs()
                        .total_cmp(&(b.refresh_hz - snap.refresh_hz).abs())
                })
                .cloned()
        })
        .or_else(|| primary.current_mode.clone())
        .or_else(|| primary.preferred_mode.clone())
        .ok_or_else(|| LayoutError::PrimaryInactive(primary.name.clone()))?;
    let primary_scale = primary_snap.map_or_else(|| live_scale(primary), |s| s.scale());

    let crtcs = assign_crtcs(topology, &planned_outputs(roles));
    let primary_crtc = crtc_of(&crtcs, primary)?;

    let mut extra_plans = Vec::new();
    for extra in &roles.extra_working_outputs {
        if let (Some(geom), Some(mode)) = (extra.geometry, &extra.current_mode) {
            if let Ok(crtc) = crtc_of(&crtcs, extra) {
                let (ew, eh) =
                    logical_dimensions(mode.width, mode.height, extra.rotation, live_scale(extra));
                extra_plans.push((extra, crtc, mode.clone(), geom, ew, eh));
            }
        }
    }

    let others_fit = |poster: &OutputInfo| {
        let mut others = roles.poster_outputs.iter().filter(|o| o.id != poster.id);
        others.any(|o| crtcs.contains_key(&o.id))
    };
    let mut poster_modes = Vec::with_capacity(roles.poster_outputs.len());
    for poster in &roles.poster_outputs {
        let mode = select_restore_mode(
            poster,
            &mirror_cfg.restore_mode,
            mirror_cfg.max_refresh,
            snapshot,
        )
        .ok_or_else(|| LayoutError::NoSuitableMode {
            output: poster.name.clone(),
        })?;
        let crtc = match crtc_of(&crtcs, poster) {
            // One monitor more than the hardware can drive must not keep the others in a mirror.
            Err(_) if poster.geometry.is_none() && others_fit(poster) => continue,
            other => other?,
        };
        let scale = match snapshot.and_then(|s| s.find(&poster.name)) {
            Some(snap) => snap.scale(),
            // A mirrored output reports the primary's area, which says nothing about its own scale.
            None if shares_origin(poster, primary) => 1.0,
            None => live_scale(poster),
        };
        poster_modes.push((poster, crtc, mode, scale));
    }

    if let Some(snap) = snapshot {
        if let Some(plan) = try_plan_from_snapshot(
            topology,
            primary,
            primary_crtc,
            &primary_mode,
            primary_scale,
            &extra_plans,
            &poster_modes,
            snap,
            mirror_cfg.placement,
            negative_origin,
        ) {
            return Ok(plan);
        }
    }

    let (p_eff_w, p_eff_h) = logical_dimensions(
        primary_mode.width,
        primary_mode.height,
        primary.rotation,
        primary_scale,
    );

    let mut raw_positions: Vec<(i32, i32, OutputPlan)> =
        Vec::with_capacity(1 + extra_plans.len() + poster_modes.len());
    raw_positions.push((
        0,
        0,
        OutputPlan {
            output_id: primary.id,
            name: primary.name.clone(),
            crtc: primary_crtc,
            x: 0,
            y: 0,
            mode_id: primary_mode.id,
            width: p_eff_w,
            height: p_eff_h,
            rotation: primary.rotation,
            is_primary: true,
        },
    ));

    let p_orig_x = primary.geometry.map_or(0, |g| i32::from(g.x));
    let p_orig_y = primary.geometry.map_or(0, |g| i32::from(g.y));
    let mut work_right = i32::from(p_eff_w);
    let mut work_left = 0i32;
    let mut work_bottom = i32::from(p_eff_h);
    let mut work_top = 0i32;

    for (extra, crtc, mode, geom, ew, eh) in extra_plans {
        let rel_x = i32::from(geom.x) - p_orig_x;
        let rel_y = i32::from(geom.y) - p_orig_y;
        work_right = work_right.max(rel_x + i32::from(ew));
        work_left = work_left.min(rel_x);
        work_bottom = work_bottom.max(rel_y + i32::from(eh));
        work_top = work_top.min(rel_y);
        raw_positions.push((
            rel_x,
            rel_y,
            OutputPlan {
                output_id: extra.id,
                name: extra.name.clone(),
                crtc,
                x: 0,
                y: 0,
                mode_id: mode.id,
                width: ew,
                height: eh,
                rotation: extra.rotation,
                is_primary: false,
            },
        ));
    }

    match mirror_cfg.placement {
        Placement::RightOfPrimary => {
            let mut cursor_x = work_right;
            for (poster, crtc, mode, scale) in poster_modes {
                let (eff_w, eff_h) =
                    logical_dimensions(mode.width, mode.height, poster.rotation, scale);
                let x = cursor_x;
                cursor_x += i32::from(eff_w);
                raw_positions.push((
                    x,
                    0,
                    OutputPlan {
                        output_id: poster.id,
                        name: poster.name.clone(),
                        crtc,
                        x: 0,
                        y: 0,
                        mode_id: mode.id,
                        width: eff_w,
                        height: eff_h,
                        rotation: poster.rotation,
                        is_primary: false,
                    },
                ));
            }
        }
        Placement::LeftOfPrimary => {
            let mut cursor_x = work_left;
            for (poster, crtc, mode, scale) in poster_modes {
                let (eff_w, eff_h) =
                    logical_dimensions(mode.width, mode.height, poster.rotation, scale);
                cursor_x -= i32::from(eff_w);
                raw_positions.push((
                    cursor_x,
                    0,
                    OutputPlan {
                        output_id: poster.id,
                        name: poster.name.clone(),
                        crtc,
                        x: 0,
                        y: 0,
                        mode_id: mode.id,
                        width: eff_w,
                        height: eff_h,
                        rotation: poster.rotation,
                        is_primary: false,
                    },
                ));
            }
        }
        Placement::BelowPrimary => {
            let mut cursor_y = work_bottom;
            for (poster, crtc, mode, scale) in poster_modes {
                let (eff_w, eff_h) =
                    logical_dimensions(mode.width, mode.height, poster.rotation, scale);
                let y = cursor_y;
                cursor_y += i32::from(eff_h);
                raw_positions.push((
                    0,
                    y,
                    OutputPlan {
                        output_id: poster.id,
                        name: poster.name.clone(),
                        crtc,
                        x: 0,
                        y: 0,
                        mode_id: mode.id,
                        width: eff_w,
                        height: eff_h,
                        rotation: poster.rotation,
                        is_primary: false,
                    },
                ));
            }
        }
        Placement::AbovePrimary => {
            let mut cursor_y = work_top;
            for (poster, crtc, mode, scale) in poster_modes {
                let (eff_w, eff_h) =
                    logical_dimensions(mode.width, mode.height, poster.rotation, scale);
                cursor_y -= i32::from(eff_h);
                raw_positions.push((
                    0,
                    cursor_y,
                    OutputPlan {
                        output_id: poster.id,
                        name: poster.name.clone(),
                        crtc,
                        x: 0,
                        y: 0,
                        mode_id: mode.id,
                        width: eff_w,
                        height: eff_h,
                        rotation: poster.rotation,
                        is_primary: false,
                    },
                ));
            }
        }
    }

    let (min_x, min_y) = if negative_origin {
        (0, 0)
    } else {
        (
            raw_positions.iter().map(|(x, _, _)| *x).min().unwrap_or(0),
            raw_positions.iter().map(|(_, y, _)| *y).min().unwrap_or(0),
        )
    };

    let planned = raw_positions
        .into_iter()
        .map(|(x, y, mut p)| {
            p.x = (x - min_x) as i16;
            p.y = (y - min_y) as i16;
            p
        })
        .collect();

    finalize_plan(topology, primary.id, planned)
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn try_plan_from_snapshot(
    topology: &ScreenTopology,
    primary: &OutputInfo,
    primary_crtc: u32,
    primary_mode: &ModeInfo,
    primary_scale: f64,
    extra_plans: &[(&OutputInfo, u32, ModeInfo, Rect, u16, u16)],
    poster_modes: &[(&OutputInfo, u32, ModeInfo, f64)],
    snap: &DisplaySnapshot,
    placement: Placement,
    negative_origin: bool,
) -> Option<LayoutPlan> {
    let p_snap = snap.find(&primary.name)?;
    let (p_w, p_h) = logical_dimensions(
        primary_mode.width,
        primary_mode.height,
        p_snap.rotation,
        primary_scale,
    );
    let p_rect = Rect::new(p_snap.x, p_snap.y, p_w, p_h);

    // Recorded place of every output that has one, with the size it is going to have.
    let extras = extra_plans.iter().filter_map(|(extra, _, mode, ..)| {
        let s = snap.find(&extra.name)?;
        let size = logical_dimensions(mode.width, mode.height, s.rotation, live_scale(extra));
        Some((s, size))
    });
    let posters = poster_modes.iter().filter_map(|(poster, _, mode, scale)| {
        let s = snap.find(&poster.name)?;
        let size = logical_dimensions(mode.width, mode.height, s.rotation, *scale);
        Some((s, size))
    });
    let (recorded, sizes): (Vec<&OutputSnapshot>, Vec<(u16, u16)>) = extras.chain(posters).unzip();
    let rects: Vec<Rect> = recorded.iter().map(|s| s.rect()).collect();
    let places = follow_new_sizes((p_snap.rect(), p_rect), &rects, &sizes);
    let place_of = |name: &str| {
        let index = recorded.iter().position(|s| s.name == name)?;
        Some((places[index], recorded[index].rotation))
    };

    let mut rects = vec![p_rect];
    let mut planned = vec![OutputPlan {
        output_id: primary.id,
        name: primary.name.clone(),
        crtc: primary_crtc,
        x: p_snap.x,
        y: p_snap.y,
        mode_id: primary_mode.id,
        width: p_w,
        height: p_h,
        rotation: p_snap.rotation,
        is_primary: true,
    }];

    for (extra, crtc, mode, geom, ew, eh) in extra_plans {
        let known = place_of(&extra.name);
        let (r, rotation) = known.unwrap_or((Rect::new(geom.x, geom.y, *ew, *eh), extra.rotation));
        // Working outputs may share an area if the user had recorded them that way.
        if known.is_none() && rects.iter().any(|existing| existing.overlaps(r)) {
            return None;
        }
        rects.push(r);
        planned.push(OutputPlan {
            output_id: extra.id,
            name: extra.name.clone(),
            crtc: *crtc,
            x: r.x,
            y: r.y,
            mode_id: mode.id,
            width: r.width,
            height: r.height,
            rotation,
            is_primary: false,
        });
    }

    // Outputs with a recorded place come first, so a new monitor is put next to them instead of
    // moving them.
    let (known, unknown): (Vec<_>, Vec<_>) = poster_modes
        .iter()
        .partition(|(poster, ..)| snap.find(&poster.name).is_some());
    for (poster, crtc, mode, scale) in known.into_iter().chain(unknown) {
        let known = place_of(&poster.name);
        let rotation = known.map_or(poster.rotation, |(_, rotation)| rotation);
        let (eff_w, eff_h) = logical_dimensions(mode.width, mode.height, rotation, *scale);
        let r = known
            .map(|(place, _)| place)
            .filter(|r| !rects.iter().any(|existing| existing.overlaps(*r)))
            .unwrap_or_else(|| place_beside(&rects, p_rect, eff_w, eff_h, placement));
        rects.push(r);
        planned.push(OutputPlan {
            output_id: poster.id,
            name: poster.name.clone(),
            crtc: *crtc,
            x: r.x,
            y: r.y,
            mode_id: mode.id,
            width: eff_w,
            height: eff_h,
            rotation,
            is_primary: false,
        });
    }

    if !negative_origin {
        normalize_origin(&mut planned);
    }
    finalize_plan(topology, primary.id, planned).ok()
}

/// Places recorded outputs that are going to have other sizes than the recorded ones. The primary
/// stays where it is, given as recorded and as planned. Every other output keeps its distance to the
/// neighbours between itself and the primary, so nobody changes sides or moves further than the new
/// sizes require.
fn follow_new_sizes(primary: (Rect, Rect), recorded: &[Rect], sizes: &[(u16, u16)]) -> Vec<Rect> {
    let away = |r: &Rect| {
        let p = primary.0;
        let gap = |start: i32, end: i32, p_start: i32, p_end: i32| {
            (start - p_end).max(p_start - end).max(0)
        };
        gap(r.x.into(), r.right(), p.x.into(), p.right())
            + gap(r.y.into(), r.bottom(), p.y.into(), p.bottom())
    };
    let mut nearest_first: Vec<usize> = (0..recorded.len()).collect();
    nearest_first.sort_by_key(|i| away(&recorded[*i]));

    let mut placed = vec![primary];
    let mut places = recorded.to_vec();
    for i in nearest_first {
        places[i] = keep_beside_neighbours(recorded[i], sizes[i], &placed);
        placed.push((recorded[i], places[i]));
    }
    let collision = placed.iter().enumerate().any(|(i, (was, now))| {
        placed[i + 1..]
            .iter()
            .any(|(other_was, other)| now.overlaps(*other) && !was.overlaps(*other_was))
    });
    if collision {
        // Not a row or a column. The caller finds a free place for whoever is in the way.
        let resized = recorded.iter().zip(sizes);
        return resized
            .map(|(r, (w, h))| Rect::new(r.x, r.y, *w, *h))
            .collect();
    }
    places
}

/// Where an output recorded at `was` goes with its new size, next to neighbours that are `placed`
/// already (as recorded, as planned).
fn keep_beside_neighbours(was: Rect, size: (u16, u16), placed: &[(Rect, Rect)]) -> Rect {
    type Span = fn(Rect) -> (i32, i32);
    let across: Span = |r| (r.x.into(), r.right());
    let down: Span = |r| (r.y.into(), r.bottom());
    // Scaled outputs that touch each other can overlap by a rounded pixel.
    const ROUNDING: i32 = 2;
    let along = |span: Span, other_span: Span, length: u16| {
        let (start, end) = span(was);
        let (side_start, side_end) = other_span(was);
        let (mut after, mut before) = (None, None);
        for (neighbour, now) in placed {
            let (other_start, other_end) = other_span(*neighbour);
            if other_start >= side_end || other_end <= side_start {
                continue; // not in the same row or column
            }
            let ((n_start, n_end), (now_start, now_end)) = (span(*neighbour), span(*now));
            if start + ROUNDING >= n_end {
                after = after.max(Some(now_end + start - n_end));
            } else if end <= n_start + ROUNDING {
                let limit = now_start + end - n_start;
                before = Some(before.map_or(limit, |b: i32| b.min(limit)));
            }
        }
        let place = after.or(before.map(|b| b - i32::from(length)));
        let place = place.unwrap_or(start);
        place.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    };
    let (width, height) = size;
    Rect::new(
        along(across, down, width),
        along(down, across, height),
        width,
        height,
    )
}

/// Free place for an output nothing is recorded about, on the configured side of all others.
fn place_beside(taken: &[Rect], primary: Rect, w: u16, h: u16, placement: Placement) -> Rect {
    let clamp = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    let left = taken.iter().map(|r| i32::from(r.x)).min().unwrap_or(0);
    let top = taken.iter().map(|r| i32::from(r.y)).min().unwrap_or(0);
    let right = taken.iter().map(|r| r.right()).max().unwrap_or(0);
    let bottom = taken.iter().map(|r| r.bottom()).max().unwrap_or(0);
    let (x, y) = match placement {
        Placement::RightOfPrimary => (clamp(right), primary.y),
        Placement::LeftOfPrimary => (clamp(left - i32::from(w)), primary.y),
        Placement::BelowPrimary => (primary.x, clamp(bottom)),
        Placement::AbovePrimary => (primary.x, clamp(top - i32::from(h))),
    };
    Rect::new(x, y, w, h)
}

/// Plans exactly the recorded layout for the outputs that are still connected. Outputs named in
/// `off` are left out of the plan, which means they have to be switched off. Active outputs that
/// were not there when the layout was recorded keep their place, or move aside if it is taken.
pub fn plan_recorded_layout(
    topology: &ScreenTopology,
    recorded: &DisplaySnapshot,
    off: &[String],
    negative_origin: bool,
) -> Result<LayoutPlan, LayoutError> {
    let wanted: Vec<&OutputInfo> = topology
        .outputs
        .iter()
        .filter(|o| o.connected && !off.contains(&o.name))
        .filter(|o| o.geometry.is_some() || recorded.find(&o.name).is_some())
        .collect();
    let crtcs = assign_crtcs(topology, &wanted);
    let mut planned: Vec<OutputPlan> = Vec::new();
    let mut newcomers: Vec<&OutputInfo> = Vec::new();

    for output in wanted {
        let Some(rec) = recorded.find(&output.name) else {
            newcomers.push(output);
            continue;
        };
        let only_this = DisplaySnapshot {
            outputs: vec![rec.clone()],
        };
        // The refresh cap does not matter here: a recorded mode is taken as it is, and without a
        // match the preferred mode is as good as any.
        let mode = select_restore_mode(
            output,
            &RestoreMode::Snapshot,
            f64::INFINITY,
            Some(&only_this),
        )
        .ok_or_else(|| LayoutError::NoSuitableMode {
            output: output.name.clone(),
        })?;
        let (width, height) = if (mode.width, mode.height) == rec.physical_size() {
            (rec.width, rec.height)
        } else {
            logical_dimensions(mode.width, mode.height, rec.rotation, rec.scale())
        };
        planned.push(OutputPlan {
            output_id: output.id,
            name: output.name.clone(),
            crtc: crtc_of(&crtcs, output)?,
            x: rec.x,
            y: rec.y,
            mode_id: mode.id,
            width,
            height,
            rotation: rec.rotation,
            is_primary: rec.is_primary,
        });
    }

    let complete = recorded
        .outputs
        .iter()
        .all(|rec| planned.iter().any(|p| p.name == rec.name));
    for output in newcomers {
        let (Some(geom), Some(mode)) = (output.geometry, &output.current_mode) else {
            continue;
        };
        let rects: Vec<Rect> = planned
            .iter()
            .map(|p| Rect::new(p.x, p.y, p.width, p.height))
            .collect();
        let place = if rects.iter().any(|r| r.overlaps(geom)) {
            let side = Placement::RightOfPrimary;
            place_beside(&rects, rects[0], geom.width, geom.height, side)
        } else {
            geom
        };
        planned.push(OutputPlan {
            output_id: output.id,
            name: output.name.clone(),
            crtc: crtc_of(&crtcs, output)?,
            x: place.x,
            y: place.y,
            mode_id: mode.id,
            width: geom.width,
            height: geom.height,
            rotation: output.rotation,
            is_primary: false,
        });
    }
    if planned.is_empty() {
        return Err(LayoutError::NoConnectedOutputs);
    }

    // Without a recorded primary there was none. If the recorded one is gone, somebody has to
    // take over.
    let had_primary = recorded.outputs.iter().any(|o| o.is_primary);
    if had_primary && !planned.iter().any(|p| p.is_primary) {
        let current = topology.outputs.iter().find(|o| o.is_primary);
        let heir = current
            .and_then(|c| planned.iter().position(|p| p.output_id == c.id))
            .unwrap_or(0);
        planned[heir].is_primary = true;
    }
    let primary_id = planned
        .iter()
        .find(|p| p.is_primary)
        .map_or(0, |p| p.output_id);

    // A missing output can leave a hole at the origin that the pointer and windows get lost in.
    if !complete && !negative_origin {
        normalize_origin(&mut planned);
    }
    finalize_plan(topology, primary_id, planned)
}

/// Moves the layout so its top-left corner is exactly `(0, 0)`. Without this, a primary that sat
/// right of a secondary keeps its offset after that secondary was unplugged.
fn normalize_origin(planned: &mut [OutputPlan]) {
    let min_x = planned.iter().map(|p| i32::from(p.x)).min().unwrap_or(0);
    let min_y = planned.iter().map(|p| i32::from(p.y)).min().unwrap_or(0);
    for p in planned {
        p.x = (i32::from(p.x) - min_x) as i16;
        p.y = (i32::from(p.y) - min_y) as i16;
    }
}

fn finalize_plan(
    topology: &ScreenTopology,
    primary_output_id: u32,
    outputs: Vec<OutputPlan>,
) -> Result<LayoutPlan, LayoutError> {
    let mut max_right = 0i32;
    let mut max_bottom = 0i32;
    for o in &outputs {
        max_right = max_right.max(i32::from(o.x) + i32::from(o.width));
        max_bottom = max_bottom.max(i32::from(o.y) + i32::from(o.height));
    }

    let screen_width = (max_right as u16).max(topology.min_width);
    let screen_height = (max_bottom as u16).max(topology.min_height);

    if screen_width > topology.max_width || screen_height > topology.max_height {
        return Err(LayoutError::ScreenSizeOutOfRange {
            width: screen_width,
            height: screen_height,
            max_w: topology.max_width,
            max_h: topology.max_height,
        });
    }

    Ok(LayoutPlan {
        screen_width,
        screen_height,
        primary_output_id,
        outputs,
    })
}

/// Whether positions, modes and rotations are the planned ones. Unlike [`is_layout_satisfied`] this
/// ignores CRTCs, the root size and the primary flag, which not every display server reports.
pub fn is_plan_visible(topology: &ScreenTopology, plan: &LayoutPlan) -> bool {
    plan.outputs.iter().all(|p| {
        topology.outputs.iter().any(|o| {
            o.name == p.name
                && o.geometry == Some(Rect::new(p.x, p.y, p.width, p.height))
                && o.rotation == p.rotation
                && o.current_mode.as_ref().is_some_and(|m| m.id == p.mode_id)
        })
    })
}

pub fn is_layout_satisfied(topology: &ScreenTopology, plan: &LayoutPlan) -> bool {
    if topology.screen_width != plan.screen_width || topology.screen_height != plan.screen_height {
        return false;
    }
    let unplanned_active =
        |o: &OutputInfo| o.geometry.is_some() && !plan.outputs.iter().any(|p| p.output_id == o.id);
    if topology.outputs.iter().any(unplanned_active) {
        return false;
    }
    for planned in &plan.outputs {
        let Some(cur) = topology.outputs.iter().find(|o| o.id == planned.output_id) else {
            return false;
        };
        if cur.is_primary != planned.is_primary {
            return false;
        }
        if cur.crtc != Some(planned.crtc) {
            return false;
        }
        if cur.rotation != planned.rotation {
            return false;
        }
        let Some(geom) = cur.geometry else {
            return false;
        };
        let Some(mode) = &cur.current_mode else {
            return false;
        };
        if geom.x != planned.x
            || geom.y != planned.y
            || geom.width != planned.width
            || geom.height != planned.height
            || mode.id != planned.mode_id
        {
            return false;
        }
    }
    true
}
