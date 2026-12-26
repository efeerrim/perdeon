use tracing::{debug, warn};
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::{self, BarrierDirections, ConnectionExt as XFixesExt};
use x11rb::protocol::xproto::ConnectionExt as XProtoExt;
use x11rb::rust_connection::RustConnection;

use crate::config::PointerPolicy;
use crate::x11::types::{BarrierDirectionMask, BarrierLine, Rect};

/// XFixes >= 5.0 pointer barrier desteğini sorgular.
pub fn supports_pointer_barriers(conn: &RustConnection) -> bool {
    match conn.xfixes_query_version(5, 0) {
        Ok(cookie) => match cookie.reply() {
            Ok(ver) => {
                debug!(
                    major = ver.major_version,
                    minor = ver.minor_version,
                    "XFixes sürümü algılandı"
                );
                ver.major_version >= 5
            }
            Err(err) => {
                debug!(error = %err, "XFixes yanıtı alınamadı");
                false
            }
        },
        Err(err) => {
            debug!(error = %err, "XFixes uzantısı kullanılamıyor");
            false
        }
    }
}

/// Computes one-way XFixes pointer barriers confining the pointer strictly to `primary`.
///
/// Each barrier permits movement BACK into `primary` and blocks movement OUT of `primary`
/// (solving the bi-directional trap where absolute touch/tablet events or races strand the cursor).
pub fn compute_barriers(primary: Rect, virtual_screen: (u16, u16)) -> Vec<BarrierLine> {
    let screen_w = i32::from(virtual_screen.0);
    let screen_h = i32::from(virtual_screen.1);
    let mut barriers = Vec::new();

    if primary.width == 0 || primary.height == 0 || screen_w <= 0 || screen_h <= 0 {
        return barriers;
    }

    let x1 = i32::from(primary.x);
    let y1 = i32::from(primary.y);
    let x2 = primary.right();
    let y2 = primary.bottom();

    // Right edge of primary: block +X (exiting right), ALLOW -X (returning left into primary).
    if x2 < screen_w && x2 >= 0 {
        barriers.push(BarrierLine {
            x1: x2 as u16,
            y1: 0,
            x2: x2 as u16,
            y2: virtual_screen.1,
            allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_X,
        });
    }

    // Left edge of primary: block -X (exiting left), ALLOW +X (returning right into primary).
    if x1 > 0 {
        barriers.push(BarrierLine {
            x1: x1 as u16,
            y1: 0,
            x2: x1 as u16,
            y2: virtual_screen.1,
            allowed_directions: BarrierDirectionMask::ALLOW_POSITIVE_X,
        });
    }

    // Bottom edge of primary: block +Y (exiting down), ALLOW -Y (returning up into primary).
    if y2 < screen_h && y2 >= 0 {
        barriers.push(BarrierLine {
            x1: 0,
            y1: y2 as u16,
            x2: virtual_screen.0,
            y2: y2 as u16,
            allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_Y,
        });
    }

    // Top edge of primary: block -Y (exiting up), ALLOW +Y (returning down into primary).
    if y1 > 0 {
        barriers.push(BarrierLine {
            x1: 0,
            y1: y1 as u16,
            x2: virtual_screen.0,
            y2: y1 as u16,
            allowed_directions: BarrierDirectionMask::ALLOW_POSITIVE_Y,
        });
    }

    barriers
}

/// Computes one-way XFixes pointer barriers respecting `PointerPolicy`:
/// - `Disabled`: 0 barriers.
/// - `PrimaryOnly`: seals all edges of `primary` facing virtual screen space (one-way inward).
/// - `BlockPosterOutputs`: seals every outer edge of every `blocked_rects` (poster monitor)
///   so on 3+ monitor setups users can move freely across ALL non-poster working monitors while
///   still being blocked from entering any poster display (and never trapped inside one!).
pub fn compute_barriers_for_policy(
    policy: PointerPolicy,
    primary: Rect,
    allowed_rects: &[Rect],
    blocked_rects: &[Rect],
    virtual_screen: (u16, u16),
) -> Vec<BarrierLine> {
    match policy {
        PointerPolicy::Disabled => Vec::new(),
        PointerPolicy::PrimaryOnly => compute_barriers(primary, virtual_screen),
        PointerPolicy::BlockPosterOutputs => {
            if blocked_rects.is_empty() {
                return Vec::new();
            }
            // Classic 2-monitor case (single allowed display == primary): sealing primary's edges
            // also seals dead-space extensions cleanly.
            if allowed_rects.len() <= 1 && allowed_rects.first().copied() == Some(primary) {
                return compute_barriers(primary, virtual_screen);
            }

            let screen_w = i32::from(virtual_screen.0);
            let screen_h = i32::from(virtual_screen.1);
            let mut barriers = Vec::new();

            for &b in blocked_rects {
                if b.width == 0 || b.height == 0 {
                    continue;
                }
                let bx1 = i32::from(b.x).clamp(0, screen_w);
                let by1 = i32::from(b.y).clamp(0, screen_h);
                let bx2 = b.right().clamp(0, screen_w);
                let by2 = b.bottom().clamp(0, screen_h);

                // Left edge of poster monitor: block +X entry, ALLOW -X escape back left.
                if bx1 > 0 && by2 > by1 {
                    for (sy1, sy2) in
                        uncovered_edge_spans(blocked_rects, b, bx1 - 1, by1, by2, true)
                    {
                        barriers.push(BarrierLine {
                            x1: bx1 as u16,
                            y1: sy1 as u16,
                            x2: bx1 as u16,
                            y2: sy2 as u16,
                            allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_X,
                        });
                    }
                }

                // Right edge of poster monitor: block -X entry, ALLOW +X escape back right.
                if bx2 < screen_w && by2 > by1 {
                    for (sy1, sy2) in uncovered_edge_spans(blocked_rects, b, bx2, by1, by2, true) {
                        barriers.push(BarrierLine {
                            x1: bx2 as u16,
                            y1: sy1 as u16,
                            x2: bx2 as u16,
                            y2: sy2 as u16,
                            allowed_directions: BarrierDirectionMask::ALLOW_POSITIVE_X,
                        });
                    }
                }

                // Top edge of poster monitor: block +Y entry, ALLOW -Y escape back up.
                if by1 > 0 && bx2 > bx1 {
                    for (sx1, sx2) in
                        uncovered_edge_spans(blocked_rects, b, by1 - 1, bx1, bx2, false)
                    {
                        barriers.push(BarrierLine {
                            x1: sx1 as u16,
                            y1: by1 as u16,
                            x2: sx2 as u16,
                            y2: by1 as u16,
                            allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_Y,
                        });
                    }
                }

                // Bottom edge of poster monitor: block -Y entry, ALLOW +Y escape back down.
                if by2 < screen_h && bx2 > bx1 {
                    for (sx1, sx2) in uncovered_edge_spans(blocked_rects, b, by2, bx1, bx2, false) {
                        barriers.push(BarrierLine {
                            x1: sx1 as u16,
                            y1: by2 as u16,
                            x2: sx2 as u16,
                            y2: by2 as u16,
                            allowed_directions: BarrierDirectionMask::ALLOW_POSITIVE_Y,
                        });
                    }
                }
            }

            barriers
        }
    }
}

/// Subtracts sub-intervals covered by neighboring blocked (poster) rects along an edge so
/// unequal-height adjacent poster monitors NEVER leave an unguarded seam next to a work monitor.
fn uncovered_edge_spans(
    blocked_rects: &[Rect],
    current: Rect,
    probe_coord: i32,
    span_start: i32,
    span_end: i32,
    vertical_edge: bool,
) -> Vec<(i32, i32)> {
    if span_end <= span_start {
        return Vec::new();
    }
    let mut covered: Vec<(i32, i32)> = Vec::new();
    for &other in blocked_rects {
        if other == current {
            continue;
        }
        if vertical_edge {
            if probe_coord >= i32::from(other.x) && probe_coord < other.right() {
                let s = i32::from(other.y).max(span_start);
                let e = other.bottom().min(span_end);
                if e > s {
                    covered.push((s, e));
                }
            }
        } else if probe_coord >= i32::from(other.y) && probe_coord < other.bottom() {
            let s = i32::from(other.x).max(span_start);
            let e = other.right().min(span_end);
            if e > s {
                covered.push((s, e));
            }
        }
    }
    covered.sort_unstable();
    let mut result = Vec::new();
    let mut cursor = span_start;
    for (cs, ce) in covered {
        if cs > cursor {
            result.push((cursor, cs));
        }
        cursor = cursor.max(ce);
    }
    if cursor < span_end {
        result.push((cursor, span_end));
    }
    result
}

fn directions_from_mask(mask: BarrierDirectionMask) -> BarrierDirections {
    let mut dirs = BarrierDirections::default();
    let bits = mask.bits();
    if bits & BarrierDirectionMask::ALLOW_POSITIVE_X.bits() != 0 {
        dirs |= BarrierDirections::POSITIVE_X;
    }
    if bits & BarrierDirectionMask::ALLOW_POSITIVE_Y.bits() != 0 {
        dirs |= BarrierDirections::POSITIVE_Y;
    }
    if bits & BarrierDirectionMask::ALLOW_NEGATIVE_X.bits() != 0 {
        dirs |= BarrierDirections::NEGATIVE_X;
    }
    if bits & BarrierDirectionMask::ALLOW_NEGATIVE_Y.bits() != 0 {
        dirs |= BarrierDirections::NEGATIVE_Y;
    }
    dirs
}

/// Creates directional (one-way) XFixes pointer barriers on the X server.
/// If any barrier fails, cleans up previously created barriers and returns `Err`.
pub fn create_barriers(
    conn: &RustConnection,
    root: u32,
    lines: &[BarrierLine],
) -> Result<Vec<xfixes::Barrier>, String> {
    let mut created = Vec::with_capacity(lines.len());
    for line in lines {
        let id = conn
            .generate_id()
            .map_err(|e| format!("XID üretilemedi: {e}"))?;
        let dirs = directions_from_mask(line.allowed_directions);
        let cookie = conn
            .xfixes_create_pointer_barrier(id, root, line.x1, line.y1, line.x2, line.y2, dirs, &[])
            .map_err(|e| format!("CreatePointerBarrier gönderilemedi: {e}"))?;
        if let Err(err) = cookie.check() {
            destroy_barriers(conn, &created);
            return Err(format!("XFixes CreatePointerBarrier reddedildi: {err}"));
        }
        created.push(id);
    }
    let _ = conn.flush();
    Ok(created)
}

/// Oluşturulmuş tüm pointer barrier kaynaklarını X sunucusunda serbest bırakır.
pub fn destroy_barriers(conn: &RustConnection, barriers: &[xfixes::Barrier]) {
    if barriers.is_empty() {
        return;
    }
    for &id in barriers {
        if let Err(err) = conn.xfixes_delete_pointer_barrier(id) {
            warn!(barrier = id, error = %err, "Pointer barrier silinirken hata");
        }
    }
    let _ = conn.flush();
}

/// Checks if pointer is outside all `allowed_rects`; if so, warps it to the nearest edge pixel
/// of the closest allowed display (1 px tolerance). Handles multi-monitor & touch/tablet escapes.
pub fn clamp_pointer_to_allowed(
    conn: &RustConnection,
    root: u32,
    allowed_rects: &[Rect],
) -> Result<bool, String> {
    if allowed_rects.is_empty() {
        return Ok(false);
    }
    let reply = conn
        .query_pointer(root)
        .map_err(|e| format!("QueryPointer gönderilemedi: {e}"))?
        .reply()
        .map_err(|e| format!("QueryPointer yanıtı alınamadı: {e}"))?;

    let px = i32::from(reply.root_x);
    let py = i32::from(reply.root_y);
    if allowed_rects.iter().any(|r| r.contains(px, py)) {
        return Ok(false);
    }

    let nearest = allowed_rects
        .iter()
        .min_by_key(|r| r.distance_sq_to_point(px, py))
        .copied()
        .unwrap_or(allowed_rects[0]);

    let (cx, cy) = nearest.clamp_point(px, py);
    conn.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, cx, cy)
        .map_err(|e| format!("WarpPointer gönderilemedi: {e}"))?;
    conn.flush()
        .map_err(|e| format!("WarpPointer flush hatası: {e}"))?;
    Ok(true)
}

/// Single-rect convenience wrapper for clamping pointer to primary display.
pub fn clamp_pointer_if_outside(
    conn: &RustConnection,
    root: u32,
    primary: Rect,
) -> Result<bool, String> {
    clamp_pointer_to_allowed(conn, root, &[primary])
}
