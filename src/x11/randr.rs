use std::collections::HashMap;

use thiserror::Error;
use tracing::{debug, info, warn};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{self, ConnectionExt as RandrExt, ModeFlag, Rotation, SetConfig};
use x11rb::protocol::xproto::ConnectionExt as XProtoExt;
use x11rb::rust_connection::RustConnection;

// Re-export platform-independent layout planner so existing callers/tests keep working seamlessly.
pub use crate::core::layout::{
    is_currently_mirrored, is_layout_satisfied, plan_mirror_layout, plan_poster_layout,
    resolve_roles, select_max_mode, select_mirror_mode, select_restore_mode, LayoutError,
    MonitorRoles,
};
pub use crate::core::types::LayoutPlan;

use crate::core::types::{ModeInfo, OutputInfo, OutputPlan, Rect, ScreenTopology};

#[derive(Debug, Error)]
pub enum RandrError {
    #[error("RandR 1.5 uzantısı kullanılamıyor: {0}")]
    ExtensionUnavailable(String),

    #[error("X11 RandR isteği başarısız: {0}")]
    Protocol(String),

    #[error("{output} için SetCrtcConfig başarısız oldu (durum: {status:?})")]
    SetCrtcFailed { output: String, status: SetConfig },

    /// The change was refused after a part of it was visible.
    #[error("{0}")]
    RolledBack(#[source] Box<RandrError>),

    #[error(transparent)]
    Layout(#[from] LayoutError),
}

/// RandR 1.5 üzerinden tüm bağlı/bağlı olmayan çıktıları, CRTC'leri ve modları okur.
pub fn query_topology(conn: &RustConnection, root: u32) -> Result<ScreenTopology, RandrError> {
    let ver = conn
        .randr_query_version(1, 5)
        .map_err(|e| RandrError::ExtensionUnavailable(e.to_string()))?
        .reply()
        .map_err(|e| RandrError::ExtensionUnavailable(e.to_string()))?;

    if ver.major_version < 1 || (ver.major_version == 1 && ver.minor_version < 3) {
        return Err(RandrError::ExtensionUnavailable(format!(
            "En az RandR 1.3 (önerilen 1.5) gerekli, sunucu sürümü: {}.{}",
            ver.major_version, ver.minor_version
        )));
    }

    let root_geom = conn
        .get_geometry(root)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .reply()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;

    let size_range = conn
        .randr_get_screen_size_range(root)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .reply()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;

    let resources = conn
        .randr_get_screen_resources_current(root)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .reply()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;

    let primary_id = conn
        .randr_get_output_primary(root)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .reply()
        .map(|r| r.output)
        .unwrap_or(0);

    let mode_map: HashMap<u32, ModeInfo> = resources
        .modes
        .iter()
        .map(|m| (m.id, mode_info_from_randr(m)))
        .collect();

    let mut crtc_map = HashMap::new();
    for &crtc_id in &resources.crtcs {
        if let Ok(cookie) = conn.randr_get_crtc_info(crtc_id, resources.config_timestamp) {
            if let Ok(info) = cookie.reply() {
                crtc_map.insert(crtc_id, info);
            }
        }
    }

    let mut outputs = Vec::with_capacity(resources.outputs.len());
    for &output_id in &resources.outputs {
        let info = conn
            .randr_get_output_info(output_id, resources.config_timestamp)
            .map_err(|e| RandrError::Protocol(e.to_string()))?
            .reply()
            .map_err(|e| RandrError::Protocol(e.to_string()))?;

        let name = String::from_utf8_lossy(&info.name).into_owned();
        let connected = info.connection == randr::Connection::CONNECTED;

        let available_modes: Vec<ModeInfo> = info
            .modes
            .iter()
            .filter_map(|mid| mode_map.get(mid).cloned())
            .collect();

        let preferred_mode = if info.num_preferred > 0 {
            info.modes
                .first()
                .and_then(|mid| mode_map.get(mid).cloned())
        } else {
            available_modes.first().cloned()
        };

        let (crtc, geometry, current_mode, rotation) = if info.crtc != 0 {
            if let Some(ci) = crtc_map.get(&info.crtc) {
                let geom = if ci.width > 0 && ci.height > 0 {
                    Some(Rect::new(ci.x, ci.y, ci.width, ci.height))
                } else {
                    None
                };
                let cur_mode = if ci.mode != 0 {
                    mode_map.get(&ci.mode).cloned()
                } else {
                    None
                };
                (Some(info.crtc), geom, cur_mode, u16::from(ci.rotation))
            } else {
                (Some(info.crtc), None, None, u16::from(Rotation::ROTATE0))
            }
        } else {
            (None, None, None, u16::from(Rotation::ROTATE0))
        };

        outputs.push(OutputInfo {
            id: output_id,
            name,
            connected,
            is_primary: output_id == primary_id && primary_id != 0,
            crtc,
            geometry,
            current_mode,
            preferred_mode,
            available_modes,
            available_crtcs: info.crtcs,
            rotation,
            mm_width: info.mm_width,
            mm_height: info.mm_height,
        });
    }

    Ok(ScreenTopology {
        screen_width: root_geom.width,
        screen_height: root_geom.height,
        min_width: size_range.min_width,
        max_width: size_range.max_width,
        min_height: size_range.min_height,
        max_height: size_range.max_height,
        outputs,
    })
}

/// RandR olay bildirimlerini kök pencere üzerinde etkinleştirir veya kapatır.
pub fn set_randr_events(conn: &RustConnection, root: u32, enabled: bool) -> Result<(), RandrError> {
    let mask = if enabled {
        randr::NotifyMask::SCREEN_CHANGE
            | randr::NotifyMask::CRTC_CHANGE
            | randr::NotifyMask::OUTPUT_CHANGE
    } else {
        randr::NotifyMask::default()
    };
    conn.randr_select_input(root, mask)
        .map_err(|e| RandrError::Protocol(e.to_string()))?;
    conn.flush()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;
    Ok(())
}

pub fn select_randr_events(conn: &RustConnection, root: u32) -> Result<(), RandrError> {
    set_randr_events(conn, root, true)
}

/// RandR `ModeInfo` yapısından kesin tazeleme hızı hesaplar (`xrandr` ile birebir aynı formül).
pub fn mode_info_from_randr(m: &randr::ModeInfo) -> ModeInfo {
    let mut vtotal = f64::from(m.vtotal);
    if m.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        vtotal *= 2.0;
    }
    if m.mode_flags.contains(ModeFlag::INTERLACE) {
        vtotal /= 2.0;
    }
    let denom = f64::from(m.htotal) * vtotal;
    let refresh_hz = if denom > 0.0 && m.dot_clock > 0 {
        f64::from(m.dot_clock) / denom
    } else {
        0.0
    };
    ModeInfo {
        id: m.id,
        width: m.width,
        height: m.height,
        refresh_hz,
    }
}

/// Configuration of one CRTC. An idle one has mode 0 and no outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrtcConfig {
    pub crtc: u32,
    pub x: i16,
    pub y: i16,
    pub mode_id: u32,
    pub rotation: u16,
    pub outputs: Vec<u32>,
}

/// What brings the CRTCs in `changed` back to what they showed in `before`, in this order. A CRTC
/// may have been taken over from another output, so what counts is what the CRTC itself showed.
/// CRTCs that were idle come first, because they may hold an output that belongs on another one.
pub fn crtc_rollback(before: &ScreenTopology, changed: &[u32]) -> Vec<CrtcConfig> {
    let mut steps: Vec<CrtcConfig> = Vec::new();
    for &crtc in changed.iter().rev() {
        if steps.iter().any(|step| step.crtc == crtc) {
            continue;
        }
        let mut step = CrtcConfig {
            crtc,
            x: 0,
            y: 0,
            mode_id: 0,
            rotation: u16::from(Rotation::ROTATE0),
            outputs: Vec::new(),
        };
        for output in before.outputs.iter().filter(|o| o.crtc == Some(crtc)) {
            if let (Some(area), Some(mode)) = (output.geometry, &output.current_mode) {
                (step.x, step.y) = (area.x, area.y);
                (step.mode_id, step.rotation) = (mode.id, output.rotation);
                step.outputs.push(output.id);
            }
        }
        steps.push(step);
    }
    steps.sort_by_key(|step| !step.outputs.is_empty());
    steps
}

/// Keeps other clients from changing the layout between two steps. Window managers answer our own
/// events with a layout of theirs; the next step would then not fit the screen any more.
struct ServerGrab<'a>(&'a RustConnection);

impl<'a> ServerGrab<'a> {
    fn new(conn: &'a RustConnection) -> Result<Self, RandrError> {
        conn.grab_server()
            .map_err(|e| RandrError::Protocol(e.to_string()))?;
        Ok(Self(conn))
    }
}

impl Drop for ServerGrab<'_> {
    fn drop(&mut self) {
        let _ = self.0.ungrab_server();
        let _ = self.0.flush();
    }
}

/// Planı RandR çağrılarıyla uygular; kısmi hata durumunda CRTC + birincil + ekran boyutunu geri alır.
pub fn apply_layout_with_hook<F>(
    conn: &RustConnection,
    root: u32,
    plan: &LayoutPlan,
    before_shrink: F,
) -> Result<bool, RandrError>
where
    F: FnOnce(),
{
    // Everything up to the return uses `conn`: a request on another connection would wait for ever.
    let _grab = ServerGrab::new(conn)?;
    // Read again: `plan` is a moment old, and what is skipped or rolled back depends on this.
    let topology = &query_topology(conn, root)?;
    if is_layout_satisfied(topology, plan) {
        debug!("RandR düzeni zaten hedef durumda; geçiş atlandı");
        before_shrink();
        return Ok(false);
    }

    let resources = conn
        .randr_get_screen_resources_current(root)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .reply()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;

    let config_ts = resources.config_timestamp;
    let dpi = detect_current_dpi(conn, root, topology);
    let orig_primary = topology.outputs.iter().find(|o| o.is_primary).map(|o| o.id);

    let tmp_w = topology.screen_width.max(plan.screen_width);
    let tmp_h = topology.screen_height.max(plan.screen_height);
    let expanded_screen = tmp_w > topology.screen_width || tmp_h > topology.screen_height;
    if expanded_screen {
        set_screen_size_with_dpi(conn, root, tmp_w, tmp_h, dpi)?;
    }

    let rollback_all = |changed: &[u32], restore_primary: bool, err: RandrError| {
        let fresh_ts = conn
            .randr_get_screen_resources_current(root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.config_timestamp)
            .unwrap_or(config_ts);
        for prev in crtc_rollback(topology, changed) {
            let rot = Rotation::from(prev.rotation);
            match conn
                .randr_set_crtc_config(
                    prev.crtc,
                    x11rb::CURRENT_TIME,
                    fresh_ts,
                    prev.x,
                    prev.y,
                    prev.mode_id,
                    rot,
                    &prev.outputs,
                )
                .map_err(|e| e.to_string())
                .and_then(|c| c.reply().map_err(|e| e.to_string()))
            {
                Ok(rep) if rep.status != SetConfig::SUCCESS => {
                    warn!(crtc = prev.crtc, status = ?rep.status, "Geri alma sırasında CRTC reddedildi");
                }
                Err(err) => {
                    warn!(crtc = prev.crtc, error = %err, "Geri alma sırasında CRTC hatası");
                }
                Ok(_) => {}
            }
        }
        if restore_primary {
            let _ = conn.randr_set_output_primary(root, orig_primary.unwrap_or(0));
        }
        if expanded_screen {
            let _ = set_screen_size_with_dpi(
                conn,
                root,
                topology.screen_width,
                topology.screen_height,
                dpi,
            );
        }
        let _ = conn.flush();
        // Drivers blank an output before they find out that they cannot set its mode.
        let tried = matches!(&err, RandrError::SetCrtcFailed { status, .. } if *status == SetConfig::FAILED);
        if tried || !changed.is_empty() {
            RandrError::RolledBack(Box::new(err))
        } else {
            err
        }
    };

    let mut changed: Vec<u32> = Vec::new();

    // Outputs outside the plan are switched off first: either they were off in the layout to be
    // restored, or they were unplugged while their CRTC kept running, and the server refuses to
    // shrink the root window below an active CRTC.
    for stray in &topology.outputs {
        let Some(crtc) = stray
            .crtc
            .filter(|_| stray.geometry.is_some() && stray.current_mode.is_some())
        else {
            continue;
        };
        if plan
            .outputs
            .iter()
            .any(|p| p.output_id == stray.id || p.crtc == crtc)
        {
            continue;
        }
        let status = conn
            .randr_set_crtc_config(
                crtc,
                x11rb::CURRENT_TIME,
                config_ts,
                0,
                0,
                0,
                Rotation::ROTATE0,
                &[],
            )
            .map_err(|e| RandrError::Protocol(e.to_string()))
            .and_then(|c| c.reply().map_err(|e| RandrError::Protocol(e.to_string())))
            .map(|r| r.status);
        if !matches!(status, Ok(SetConfig::SUCCESS)) {
            warn!(output = %stray.name, ?status, "Output could not be switched off; rolling back");
            let err = match status {
                Ok(status) => RandrError::SetCrtcFailed {
                    output: stray.name.clone(),
                    status,
                },
                Err(err) => err,
            };
            return Err(rollback_all(&changed, false, err));
        }
        changed.push(crtc);
    }

    let mut ordered_plans: Vec<&OutputPlan> = plan.outputs.iter().collect();
    ordered_plans.sort_by_key(|p| if p.is_primary { 1 } else { 0 });

    for target in ordered_plans {
        let current = topology.outputs.iter().find(|o| o.id == target.output_id);
        let unchanged = current.is_some_and(|c| {
            c.crtc == Some(target.crtc)
                && c.geometry.is_some_and(|g| {
                    g.x == target.x
                        && g.y == target.y
                        && g.width == target.width
                        && g.height == target.height
                })
                && c.current_mode
                    .as_ref()
                    .is_some_and(|m| m.id == target.mode_id)
                && c.rotation == target.rotation
        });

        if unchanged {
            continue;
        }

        let rotation = Rotation::from(target.rotation);
        let reply = match conn
            .randr_set_crtc_config(
                target.crtc,
                x11rb::CURRENT_TIME,
                config_ts,
                target.x,
                target.y,
                target.mode_id,
                rotation,
                &[target.output_id],
            )
            .map_err(|e| RandrError::Protocol(e.to_string()))
            .and_then(|c| c.reply().map_err(|e| RandrError::Protocol(e.to_string())))
        {
            Ok(r) => r,
            Err(err) => {
                warn!(output = %target.name, error = %err, "SetCrtcConfig iletişim hatası; tam geri alma yapılıyor");
                return Err(rollback_all(&changed, false, err));
            }
        };

        if reply.status != SetConfig::SUCCESS {
            warn!(
                output = %target.name,
                status = ?reply.status,
                "SetCrtcConfig başarısız; kısmi RandR değişiklikleri ve ekran boyutu geri alınıyor"
            );
            let err = RandrError::SetCrtcFailed {
                output: target.name.clone(),
                status: reply.status,
            };
            return Err(rollback_all(&changed, false, err));
        }

        // The output may have left another CRTC behind.
        changed.extend(current.and_then(|c| c.crtc));
        changed.push(target.crtc);
    }

    let mut primary_changed = false;
    if orig_primary.unwrap_or(0) != plan.primary_output_id {
        if let Err(err) = conn
            .randr_set_output_primary(root, plan.primary_output_id)
            .map_err(|e| e.to_string())
            .and_then(|c| c.check().map_err(|e| e.to_string()))
        {
            return Err(rollback_all(&changed, false, RandrError::Protocol(err)));
        }
        primary_changed = true;
    }

    before_shrink();

    if plan.screen_width < tmp_w || plan.screen_height < tmp_h {
        if let Err(err) =
            set_screen_size_with_dpi(conn, root, plan.screen_width, plan.screen_height, dpi)
        {
            return Err(rollback_all(&changed, primary_changed, err));
        }
    }

    conn.flush()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;
    info!(
        screen = format!("{}x{}", plan.screen_width, plan.screen_height),
        outputs = plan.outputs.len(),
        "RandR ekran düzeni uygulandı"
    );
    Ok(true)
}

/// Computes physical DPI from the consistent `conn.setup()` root screen dimensions
/// (never mixing live RandR pixel width with static connection-time millimeters, which would
/// halve horizontal DPI after Mirror -> Poster transitions).
pub fn compute_dpi_from_screen_dims(
    width_px: u16,
    height_px: u16,
    width_mm: u16,
    height_mm: u16,
) -> (f64, f64) {
    if width_mm > 0 && height_mm > 0 && width_px > 0 && height_px > 0 {
        let dpi_x = (f64::from(width_px) * 25.4) / f64::from(width_mm);
        let dpi_y = (f64::from(height_px) * 25.4) / f64::from(height_mm);
        if dpi_x.is_finite()
            && dpi_y.is_finite()
            && (48.0..=600.0).contains(&dpi_x)
            && (48.0..=600.0).contains(&dpi_y)
        {
            return (dpi_x, dpi_y);
        }
    }
    (96.0, 96.0)
}

fn detect_current_dpi(conn: &RustConnection, root: u32, _topology: &ScreenTopology) -> (f64, f64) {
    if let Some(screen) = conn.setup().roots.iter().find(|s| s.root == root) {
        return compute_dpi_from_screen_dims(
            screen.width_in_pixels,
            screen.height_in_pixels,
            screen.width_in_millimeters,
            screen.height_in_millimeters,
        );
    }
    (96.0, 96.0)
}

fn set_screen_size_with_dpi(
    conn: &RustConnection,
    root: u32,
    width: u16,
    height: u16,
    (dpi_x, dpi_y): (f64, f64),
) -> Result<(), RandrError> {
    let mm_width = ((f64::from(width) * 25.4) / dpi_x.max(48.0))
        .round()
        .max(1.0) as u32;
    let mm_height = ((f64::from(height) * 25.4) / dpi_y.max(48.0))
        .round()
        .max(1.0) as u32;
    conn.randr_set_screen_size(root, width, height, mm_width, mm_height)
        .map_err(|e| RandrError::Protocol(e.to_string()))?
        .check()
        .map_err(|e| RandrError::Protocol(e.to_string()))?;
    Ok(())
}
