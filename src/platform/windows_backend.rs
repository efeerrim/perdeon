//! Windows 10 (build 14393+) & Windows 11 native `DisplayBackend`.
//!
//! Pure safe Rust (`#![forbid(unsafe_code)]`): all Win32 FFI calls are isolated behind
//! `perdeon_native::win32`.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use tracing::{error, warn};

use crate::config::{PointerPolicy, PosterConfig, ProtectionMode};
use crate::core::backend::{DisplayBackend, PendingArtworkJob};
use crate::core::types::{JailBackendKind, LayoutPlan, Rect, ScreenTopology};
use crate::platform::{
    has_plan_apart, is_already_mirrored, mirror_failure, plan_deviations,
    working_outputs_beside_mirror,
};
use crate::poster::{compose_poster, ArtworkSignature, ComposedPoster};
use perdeon_native::win32::{
    capture_display_config, clip_cursor, enter_clone, leave_clone, restore_mirror,
    DisplayRestorePoint, Win32PosterHost, Win32PosterTarget,
};
use perdeon_native::{NativeRect, NativeSessionEvent, NativeTrayState};

/// Curtain targets, artwork, protection mode and whether all artwork was final at the last sync.
type SyncedState = (Vec<(String, Rect)>, ArtworkSignature, ProtectionMode, bool);
type CachedFrame = (ArtworkSignature, Arc<Vec<u8>>);

fn bgra(frame: ComposedPoster) -> Arc<Vec<u8>> {
    let mut pixels = frame.into_rgba();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Arc::new(pixels)
}

pub struct WindowsDisplayBackend {
    host: Win32PosterHost,
    /// Layout to return to, and how the outputs were named in it. Only set while a mirror started
    /// by this process is in effect.
    layout_before_mirror: Option<(DisplayRestorePoint, ScreenTopology)>,
    /// Layout in which the user had mirrored some of the displays, before Perdeon separated them.
    /// Windows can only mirror all displays by itself.
    partial_mirror: Option<DisplayRestorePoint>,
    composed_cache: HashMap<(u16, u16), CachedFrame>,
    last_targets: Vec<(String, Rect)>,
    last_poster_cfg: Option<PosterConfig>,
    last_synced_state: Option<SyncedState>,
    jail_rect: Option<NativeRect>,
    jail_active: bool,
}

impl WindowsDisplayBackend {
    pub fn connect() -> Result<Self> {
        let host = Win32PosterHost::start().map_err(|e| anyhow!(e))?;
        Ok(Self {
            host,
            layout_before_mirror: None,
            partial_mirror: None,
            composed_cache: HashMap::new(),
            last_targets: Vec::new(),
            last_poster_cfg: None,
            last_synced_state: None,
            jail_rect: None,
            jail_active: false,
        })
    }

    pub fn update_tray(&self, state: NativeTrayState) {
        self.host.update_tray(state);
    }

    pub fn drain_session_events(&mut self) -> Vec<NativeSessionEvent> {
        let events = self.host.drain_events();
        if events.iter().any(|ev| {
            matches!(
                ev,
                NativeSessionEvent::DisplayChanged | NativeSessionEvent::WokeUp
            )
        }) {
            // The monitor of a curtain may have dropped out and be back already. Windows has moved
            // the curtain to another one then, although the targets are the same as before.
            self.last_synced_state = None;
        }
        events
    }

    fn build_host_targets(
        &self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
    ) -> Vec<Win32PosterTarget> {
        let strict = poster_cfg.protection_mode == ProtectionMode::Strict;
        let bg = poster_cfg.background_color.rgba();
        targets
            .iter()
            .map(|(name, rect)| {
                let w = u32::from(rect.width).max(1);
                let h = u32::from(rect.height).max(1);
                let bgra_pixels = if let Some((_, pixels)) =
                    self.composed_cache.get(&(rect.width, rect.height))
                {
                    Arc::clone(pixels)
                } else {
                    let px = [bg[2], bg[1], bg[0], 0xFF];
                    let total = (w as usize).saturating_mul(h as usize);
                    let mut buf = Vec::with_capacity(total.saturating_mul(4));
                    for _ in 0..total {
                        buf.extend_from_slice(&px);
                    }
                    Arc::new(buf)
                };
                Win32PosterTarget {
                    output_name: name.clone(),
                    rect: NativeRect {
                        x: i32::from(rect.x),
                        y: i32::from(rect.y),
                        width: w,
                        height: h,
                    },
                    strict_topmost: strict,
                    width: w,
                    height: h,
                    bgra_pixels,
                }
            })
            .collect()
    }
}

impl DisplayBackend for WindowsDisplayBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology> {
        crate::platform::query_monitors_platform()
    }

    fn supports_negative_origin(&self) -> bool {
        true
    }

    fn apply_layout_for_mirror(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        if is_already_mirrored(topology, plan) {
            return Ok(false);
        }
        let working = working_outputs_beside_mirror(topology, plan);
        if !working.is_empty() {
            return Err(anyhow!(
                "UNSUPPORTED_CAPABILITY: Windows can only mirror all displays at once, which would \
                 also mirror {}. Add it to poster_outputs or unplug it first.",
                working.join(", ")
            ));
        }
        let before = DisplayRestorePoint::capture().map_err(|err| {
            anyhow!(
                "Mirroring was not started because the current layout cannot be recorded: {err}"
            )
        })?;
        enter_clone(&before).map_err(mirror_failure)?;
        // A display that joins a running mirror must not replace the layout from before it.
        if self.layout_before_mirror.is_none() || !before.config().has_mirrored_displays() {
            self.layout_before_mirror = Some((before, topology.clone()));
        }
        Ok(true)
    }

    fn apply_layout_for_poster(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        // Only a mirrored layout has to be changed. Calling SetDisplayConfig in any other case
        // would override the user's arrangement and trigger a WM_DISPLAYCHANGE feedback loop.
        match capture_display_config() {
            Ok(now) if !now.has_mirrored_displays() || has_plan_apart(topology, plan) => {
                self.layout_before_mirror = None;
                return Ok(false);
            }
            // Remote sessions cannot be queried, and cannot be mirrored by Perdeon either.
            Err(_) if self.layout_before_mirror.is_none() => return Ok(false),
            _ => {}
        }
        let before = self.layout_before_mirror.take();
        let suitable = before
            .as_ref()
            .filter(|(_, outputs)| has_plan_apart(outputs, plan))
            .map(|(layout, _)| layout);
        if suitable.is_none() {
            // Poster mode needs displays apart that the user has mirrored. Putting that back is up
            // to `restore_original_layout`.
            let users = before.as_ref().map(|(layout, _)| layout.clone());
            let users = users.or_else(|| DisplayRestorePoint::capture().ok());
            self.partial_mirror = users.filter(|layout| !layout.mirrors_everything());
        }
        match leave_clone(suitable) {
            Ok(mut differences) => {
                if suitable.is_none() {
                    // Only Windows' own record of the extended layout is left.
                    let now = self.query_topology()?;
                    differences.extend(plan_deviations(&now, plan));
                }
                if !differences.is_empty() {
                    warn!(
                        differences = differences.join("; "),
                        "Mirroring has ended, but the previous layout is not back exactly"
                    );
                }
                Ok(true)
            }
            Err(err) => {
                self.layout_before_mirror = before;
                Err(anyhow!(err))
            }
        }
    }

    fn restore_original_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        mirrored: bool,
    ) -> Result<bool> {
        if !mirrored {
            return self.apply_layout_for_poster(topology, plan);
        }
        let partial = match &self.layout_before_mirror {
            Some((before, _)) if before.config().has_mirrored_displays() => Some(before),
            _ => self.partial_mirror.as_ref(),
        };
        // If the displays beside the mirror are gone by now, Windows can do it by itself.
        let partial = partial.filter(|layout| {
            layout.has_same_monitors() || !working_outputs_beside_mirror(topology, plan).is_empty()
        });
        let changed = if let Some(partial) = partial {
            let differences = restore_mirror(partial).map_err(|err| anyhow!(err))?;
            if !differences.is_empty() {
                warn!(
                    differences = differences.join("; "),
                    "The displays are mirrored as before, but not exactly"
                );
            }
            true
        } else {
            self.apply_layout_for_mirror(topology, plan)?
        };
        // This mirror is the user's own, so `shutdown` must not end it.
        self.layout_before_mirror = None;
        Ok(changed)
    }

    fn on_external_layout_change(&mut self) {
        self.layout_before_mirror = None;
        self.partial_mirror = None;
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<()> {
        let sig = ArtworkSignature::capture(poster_cfg);
        let desired_key = (
            targets.to_vec(),
            sig.clone(),
            poster_cfg.protection_mode,
            true,
        );
        if !force_redraw && self.last_synced_state.as_ref() == Some(&desired_key) {
            return Ok(());
        }
        self.last_targets = targets.to_vec();
        self.last_poster_cfg = Some(poster_cfg.clone());
        for (_, rect) in targets {
            let dim = (rect.width, rect.height);
            let needs = force_redraw
                || self
                    .composed_cache
                    .get(&dim)
                    .map_or(true, |(s, _)| *s != sig);
            if needs {
                let comp = compose_poster(
                    u32::from(rect.width),
                    u32::from(rect.height),
                    poster_cfg,
                    sig.clone(),
                )?;
                self.composed_cache.insert(dim, (sig.clone(), bgra(comp)));
            }
        }
        let host_targets = self.build_host_targets(targets, poster_cfg);
        self.host
            .sync_targets(host_targets)
            .map_err(|e| anyhow!(e))?;
        self.last_synced_state = Some(desired_key);
        Ok(())
    }

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        let sig = ArtworkSignature::capture(poster_cfg);
        let mut jobs = Vec::new();
        let mut seen = Vec::new();
        let mut all_cached = true;
        self.composed_cache.retain(|size, (s, _)| {
            *s == sig && targets.iter().any(|(_, r)| *size == (r.width, r.height))
        });
        for (_, rect) in targets {
            let dim = (rect.width, rect.height);
            let needs = force_redraw
                || self
                    .composed_cache
                    .get(&dim)
                    .map_or(true, |(s, _)| *s != sig);
            if needs {
                all_cached = false;
                if !seen.contains(&dim) {
                    seen.push(dim);
                    jobs.push(PendingArtworkJob {
                        width: rect.width,
                        height: rect.height,
                        poster_cfg: poster_cfg.clone(),
                        signature: sig.clone(),
                    });
                }
            }
        }
        let desired_key = (
            targets.to_vec(),
            sig,
            poster_cfg.protection_mode,
            all_cached,
        );
        if !force_redraw && self.last_synced_state.as_ref() == Some(&desired_key) {
            return Ok(jobs);
        }
        self.last_targets = targets.to_vec();
        self.last_poster_cfg = Some(poster_cfg.clone());
        let host_targets = self.build_host_targets(targets, poster_cfg);
        self.host
            .sync_targets(host_targets)
            .map_err(|e| anyhow!(e))?;
        self.last_synced_state = Some(desired_key);
        Ok(jobs)
    }

    fn apply_composed_poster(&mut self, composed: ComposedPoster) -> Result<()> {
        let dim = (
            composed.width.min(u32::from(u16::MAX)) as u16,
            composed.height.min(u32::from(u16::MAX)) as u16,
        );
        if !self
            .last_targets
            .iter()
            .any(|(_, r)| dim == (r.width, r.height))
        {
            return Ok(());
        }
        let sig = composed.signature.clone();
        self.composed_cache
            .insert(dim, (sig.clone(), bgra(composed)));
        if let Some(cfg) = self.last_poster_cfg.clone() {
            let host_targets = self.build_host_targets(&self.last_targets, &cfg);
            self.host
                .sync_targets(host_targets)
                .map_err(|e| anyhow!(e))?;
            self.last_synced_state =
                Some((self.last_targets.clone(), sig, cfg.protection_mode, true));
        }
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.host.clear_all();
        self.last_targets.clear();
        self.composed_cache.clear();
        self.last_synced_state = None;
    }

    fn enable_pointer_jail(&mut self, primary: Rect, _screen: (u16, u16)) -> Result<()> {
        let nr = NativeRect {
            x: i32::from(primary.x),
            y: i32::from(primary.y),
            width: u32::from(primary.width),
            height: u32::from(primary.height),
        };
        clip_cursor(Some(nr)).map_err(|e| anyhow!(e))?;
        self.jail_rect = Some(nr);
        self.jail_active = true;
        Ok(())
    }

    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        _screen: (u16, u16),
    ) -> Result<()> {
        if policy == PointerPolicy::Disabled {
            self.disable_pointer_jail();
            return Ok(());
        }
        // Win32 ClipCursor accepts a single bounding rectangle. When multiple working displays are
        // allowed, use their bounding union ONLY if it does NOT intersect any blocked poster
        // display; otherwise fall back safely to confining to `primary` so posters remain protected!
        let mut target_nr = NativeRect {
            x: i32::from(primary.x),
            y: i32::from(primary.y),
            width: u32::from(primary.width),
            height: u32::from(primary.height),
        };
        if policy == PointerPolicy::BlockPosterOutputs && allowed_rects.len() > 1 {
            let mut min_x = i32::MAX;
            let mut min_y = i32::MAX;
            let mut max_r = i32::MIN;
            let mut max_b = i32::MIN;
            for r in allowed_rects {
                min_x = min_x.min(i32::from(r.x));
                min_y = min_y.min(i32::from(r.y));
                max_r = max_r.max(r.right());
                max_b = max_b.max(r.bottom());
            }
            let union_intersects_blocked = blocked_rects.iter().any(|b| {
                let bx1 = i32::from(b.x);
                let by1 = i32::from(b.y);
                let bx2 = b.right();
                let by2 = b.bottom();
                min_x < bx2 && max_r > bx1 && min_y < by2 && max_b > by1
            });
            if !union_intersects_blocked && max_r > min_x && max_b > min_y {
                target_nr = NativeRect {
                    x: min_x,
                    y: min_y,
                    width: (max_r - min_x) as u32,
                    height: (max_b - min_y) as u32,
                };
            }
        }
        clip_cursor(Some(target_nr)).map_err(|e| anyhow!(e))?;
        self.jail_rect = Some(target_nr);
        self.jail_active = true;
        Ok(())
    }

    fn rearm_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        screen: (u16, u16),
    ) -> Result<()> {
        self.enable_pointer_jail_with_policy(policy, primary, allowed_rects, blocked_rects, screen)
    }

    fn disable_pointer_jail(&mut self) {
        if let Err(err) = clip_cursor(None) {
            warn!(error = %err, "Win32 ClipCursor(None) cleanup warning");
        }
        self.jail_rect = None;
        self.jail_active = false;
    }

    fn poll_pointer_jail(&mut self) {
        // Windows automatically drops ClipCursor after Alt+Tab, UAC, or screen unlock;
        // gently re-assert the configured clipping rectangle while active.
        if self.jail_active {
            if let Some(nr) = self.jail_rect {
                let _ = clip_cursor(Some(nr));
            }
        }
    }

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        (
            self.jail_active,
            JailBackendKind::Win32ClipCursor,
            usize::from(self.jail_active),
        )
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.host.active_outputs().is_empty()
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        self.host.active_outputs()
    }

    fn shutdown(&mut self) {
        self.disable_pointer_jail();
        self.close_all_poster_windows();
        // Normally the mirror has already ended; this covers a shutdown in which that failed.
        if let Some((before, _)) = self.layout_before_mirror.take() {
            if capture_display_config().map_or(true, |now| now.has_mirrored_displays()) {
                match leave_clone(Some(&before)) {
                    Ok(differences) if differences.is_empty() => {}
                    Ok(differences) => warn!(
                        differences = differences.join("; "),
                        "Mirroring has ended, but the previous layout is not back exactly"
                    ),
                    Err(err) => error!(error = %err, "The displays are still mirrored"),
                }
            }
        }
        self.composed_cache.clear();
    }
}
