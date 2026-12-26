//! macOS 12+ (Apple Silicon & Intel) native `DisplayBackend`.
//!
//! Pure safe Rust (`#![forbid(unsafe_code)]`): all CoreGraphics/AppKit/CoreFoundation FFI is
//! isolated in `perdeon_native::macos`.
//!
//! When started via `perdeon daemon`, `run_macos_main_loop` hosts `NSApplication` (`Accessory`
//! policy, no Dock icon) directly on the macOS OS main thread and supplies a `MacOsHostHandle`
//! so `NSPanel` poster curtains, `NSStatusItem` menu bar controls, `NSWorkspace` sleep/wake,
//! distributed screen lock/unlock, `CGDisplayRegisterReconfigurationCallback`, and the pointer guard
//! all execute natively without blocking the Tokio daemon loop.

use std::collections::HashMap;
use std::io::Cursor;

use anyhow::{anyhow, Result};
use image::{ImageFormat, RgbaImage};
use tracing::{error, warn};

use crate::config::{PointerGuard, PointerPolicy, PosterConfig, ProtectionMode};
use crate::core::backend::{DisplayBackend, PendingArtworkJob};
use crate::core::types::{JailBackendKind, LayoutPlan, Rect, ScreenTopology};
use crate::platform::{mirror_failure, mirror_targets, plan_deviations};
use crate::poster::{compose_poster, ArtworkSignature, ComposedPoster};
use perdeon_native::macos::{
    capture_display_snapshot, clamp_pointer_if_outside, extend_displays, is_accessibility_trusted,
    mirror_displays, restore_display_snapshot, MacOsDisplaySnapshot, MacOsHostHandle,
    MacOsPosterHost, MacOsPosterSpec, PointerKeeper, PointerOrder,
};
use perdeon_native::{NativeRect, NativeSessionEvent, NativeTrayState};

/// Curtain targets, artwork, protection mode and whether all artwork was final at the last sync.
type SyncedState = (Vec<(String, Rect)>, ArtworkSignature, ProtectionMode, bool);

pub struct MacOsDisplayBackend {
    /// Layout to return to. Only set while a mirror started by this process is in effect.
    layout_before_mirror: Option<MacOsDisplaySnapshot>,
    main_host: Option<MacOsHostHandle>,
    fallback_poster_host: MacOsPosterHost,
    composed_png_cache: HashMap<(u16, u16), (ArtworkSignature, Vec<u8>)>,
    last_targets: Vec<(String, Rect)>,
    last_poster_cfg: Option<PosterConfig>,
    last_synced_state: Option<SyncedState>,
    pointer_guard: PointerGuard,
    jail_active: bool,
    /// Whether the event tap was asked for at the last sync.
    jail_strict: bool,
    jail_allowed: Vec<NativeRect>,
    jail_fallback: NativeRect,
}

impl MacOsDisplayBackend {
    pub fn connect() -> Result<Self> {
        Self::connect_with_host(None)
    }

    pub fn connect_with_host(main_host: Option<MacOsHostHandle>) -> Result<Self> {
        Ok(Self {
            layout_before_mirror: None,
            main_host,
            fallback_poster_host: MacOsPosterHost::new(),
            composed_png_cache: HashMap::new(),
            last_targets: Vec::new(),
            last_poster_cfg: None,
            last_synced_state: None,
            pointer_guard: PointerGuard::default(),
            jail_active: false,
            jail_strict: false,
            jail_allowed: Vec::new(),
            jail_fallback: NativeRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        })
    }

    pub fn update_menu_bar(&self, state: NativeTrayState) {
        if let Some(ref host) = self.main_host {
            host.update_menu(state);
        }
    }

    pub fn drain_session_events(&mut self) -> Vec<NativeSessionEvent> {
        let Some(ref host) = self.main_host else {
            return Vec::new();
        };
        let events = host.drain_events();
        if events.iter().any(|ev| {
            matches!(
                ev,
                NativeSessionEvent::DisplayChanged | NativeSessionEvent::WokeUp
            )
        }) {
            // The display of a curtain may have dropped out and be back already. macOS has moved
            // the curtain to another one then, although the targets are the same as before.
            self.last_synced_state = None;
        }
        events
    }

    fn sync_poster_specs(&mut self, specs: Vec<MacOsPosterSpec>) -> Result<()> {
        if let Some(ref host) = self.main_host {
            host.sync_posters(specs);
            Ok(())
        } else {
            self.fallback_poster_host
                .sync_targets(&specs)
                .map_err(|e| anyhow!(e))
        }
    }

    fn build_specs(
        &self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
    ) -> Vec<MacOsPosterSpec> {
        let strict = poster_cfg.protection_mode == ProtectionMode::Strict;
        let bg = poster_cfg.background_color.rgba();
        targets
            .iter()
            .map(|(name, rect)| MacOsPosterSpec {
                output_name: name.clone(),
                rect: native_rect(rect),
                strict_above: strict,
                background_rgba: bg,
                png_bytes: self
                    .composed_png_cache
                    .get(&(rect.width, rect.height))
                    .map(|(_, bytes)| bytes.clone()),
            })
            .collect()
    }

    fn sync_pointer_guard(&mut self) {
        self.jail_strict = self.can_be_strict();
        if let Some(ref host) = self.main_host {
            host.set_pointer_confinement(self.jail_active.then(|| PointerOrder {
                allowed: self.jail_allowed.clone(),
                fallback: self.jail_fallback,
                strict: self.jail_strict,
            }));
        }
    }

    fn can_be_strict(&self) -> bool {
        self.pointer_guard.uses_permission() && is_accessibility_trusted()
    }

    fn keep_pointer_in(&mut self, allowed: Vec<NativeRect>, fallback: NativeRect) {
        self.jail_allowed = allowed;
        self.jail_fallback = fallback;
        self.jail_active = true;
        self.sync_pointer_guard();
    }
}

/// Where the displays of a plan belong that show a picture of their own. A working display the user
/// mirrors on purpose shares the primary's place and is left out.
///
/// On macOS, whichever display has origin (0, 0) becomes the Main Display (Menu Bar + Dock), so the
/// planned primary is always anchored there by subtracting its planned origin.
fn separate_origins(plan: &LayoutPlan) -> Vec<(u32, i32, i32)> {
    let (anchor_x, anchor_y) = plan
        .outputs
        .iter()
        .find(|o| o.output_id == plan.primary_output_id)
        .map(|o| (i32::from(o.x), i32::from(o.y)))
        .unwrap_or((0, 0));
    let mirrored = mirror_targets(plan);
    plan.outputs
        .iter()
        .filter(|o| !mirrored.contains(o))
        .map(|o| {
            (
                o.output_id,
                i32::from(o.x).saturating_sub(anchor_x),
                i32::from(o.y).saturating_sub(anchor_y),
            )
        })
        .collect()
}

fn native_rect(rect: &Rect) -> NativeRect {
    NativeRect {
        x: i32::from(rect.x),
        y: i32::from(rect.y),
        width: u32::from(rect.width),
        height: u32::from(rect.height),
    }
}

fn encode_composed_to_png(composed: &ComposedPoster) -> Result<Vec<u8>> {
    let img = RgbaImage::from_raw(composed.width, composed.height, composed.rgba().to_vec())
        .ok_or_else(|| anyhow!("Invalid RGBA buffer dimensions"))?;
    let mut bytes = Vec::new();
    let mut cursor = Cursor::new(&mut bytes);
    img.write_to(&mut cursor, ImageFormat::Png)?;
    Ok(bytes)
}

impl DisplayBackend for MacOsDisplayBackend {
    fn query_topology(&mut self) -> Result<ScreenTopology> {
        crate::platform::query_monitors_platform()
    }

    fn supports_negative_origin(&self) -> bool {
        true
    }

    fn apply_layout_for_mirror(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        let master_id = plan.primary_output_id;
        let targets: Vec<u32> = mirror_targets(plan).iter().map(|o| o.output_id).collect();
        if targets.is_empty() {
            return Ok(false);
        }
        let before = capture_display_snapshot().map_err(|err| {
            anyhow!(
                "Mirroring was not started because the current layout cannot be recorded: {err}"
            )
        })?;
        // Idempotent check: skip transaction if all planned displays already mirror master_id.
        if before.all_mirror(&targets, master_id) {
            return Ok(false);
        }

        if let Err(err) = mirror_displays(&targets, master_id) {
            if let Err(rollback) = restore_display_snapshot(&before) {
                error!(error = %rollback, "The layout from before the failed mirroring is not back exactly");
            }
            return Err(mirror_failure(err));
        }
        // A display that joins a running mirror must not replace the layout from before it.
        if self.layout_before_mirror.is_none() || !before.has_mirrored_displays() {
            self.layout_before_mirror = Some(before);
        }
        Ok(true)
    }

    fn apply_layout_for_poster(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        let current = capture_display_snapshot().map_err(|err| anyhow!(err))?;
        let origins = separate_origins(plan);

        // Idempotent check: skip CoreGraphics transaction if no display is mirrored and all
        // planned origins already match.
        let mirrored = origins.iter().any(|&(id, _, _)| current.is_mirroring(id));
        if !mirrored {
            self.layout_before_mirror = None;
            if origins
                .iter()
                .all(|&(id, x, y)| current.origin(id) == Some((x, y)))
            {
                return Ok(false);
            }
        }

        let before = self.layout_before_mirror.take();
        match extend_displays(&origins, before.as_ref()) {
            Ok(mut differences) => {
                if before.is_none() {
                    // After a restart the plan is all that is known about the earlier layout.
                    differences = plan_deviations(&self.query_topology()?, plan);
                }
                if !differences.is_empty() {
                    warn!(
                        differences = differences.join("; "),
                        "The displays are extended, but not exactly as planned"
                    );
                }
                Ok(true)
            }
            Err(err) => {
                if let Err(rollback) = restore_display_snapshot(&current) {
                    error!(error = %rollback, "The layout from before the failed change is not back exactly");
                }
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
        // The user may have mirrored only some of the displays that Perdeon mirrors now.
        let current = capture_display_snapshot().map_err(|err| anyhow!(err))?;
        let apart: Vec<(u32, i32, i32)> = separate_origins(plan)
            .into_iter()
            .filter(|&(id, _, _)| id != plan.primary_output_id && current.is_mirroring(id))
            .collect();
        if !apart.is_empty() {
            extend_displays(&apart, self.layout_before_mirror.as_ref())
                .map_err(|err| anyhow!(err))?;
        }
        let changed = self.apply_layout_for_mirror(topology, plan)?;
        // This mirror is the user's own, so `shutdown` must not end it.
        self.layout_before_mirror = None;
        Ok(changed || !apart.is_empty())
    }

    fn on_external_layout_change(&mut self) {
        self.layout_before_mirror = None;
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
                    .composed_png_cache
                    .get(&dim)
                    .map_or(true, |(s, _)| s != &sig);
            if needs {
                let comp = compose_poster(
                    u32::from(rect.width),
                    u32::from(rect.height),
                    poster_cfg,
                    sig.clone(),
                )?;
                let png = encode_composed_to_png(&comp)?;
                self.composed_png_cache.insert(dim, (sig.clone(), png));
            }
        }

        let specs = self.build_specs(targets, poster_cfg);
        if let Err(err) = self.sync_poster_specs(specs) {
            warn!(error = %err, "macOS NSPanel poster sync notice");
        } else {
            self.last_synced_state = Some(desired_key);
        }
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

        for (_, rect) in targets {
            let dim = (rect.width, rect.height);
            let needs = force_redraw
                || self
                    .composed_png_cache
                    .get(&dim)
                    .map_or(true, |(s, _)| s != &sig);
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

        let specs = self.build_specs(targets, poster_cfg);
        if let Err(err) = self.sync_poster_specs(specs) {
            warn!(error = %err, "macOS NSPanel initial curtain sync notice");
        } else {
            self.last_synced_state = Some(desired_key);
        }
        Ok(jobs)
    }

    fn apply_composed_poster(&mut self, composed: ComposedPoster) -> Result<()> {
        let dim = (
            composed.width.min(u32::from(u16::MAX)) as u16,
            composed.height.min(u32::from(u16::MAX)) as u16,
        );
        let png = encode_composed_to_png(&composed)?;
        self.composed_png_cache
            .insert(dim, (composed.signature, png));
        if let Some(cfg) = self.last_poster_cfg.clone() {
            let specs = self.build_specs(&self.last_targets, &cfg);
            if let Err(err) = self.sync_poster_specs(specs) {
                warn!(error = %err, "macOS NSPanel artwork update notice");
            } else {
                let sig = ArtworkSignature::capture(&cfg);
                self.last_synced_state =
                    Some((self.last_targets.clone(), sig, cfg.protection_mode, true));
            }
        }
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        if let Some(ref host) = self.main_host {
            host.clear_posters();
        } else {
            self.fallback_poster_host.clear_all();
        }
        self.last_targets.clear();
        self.last_synced_state = None;
    }

    fn enable_pointer_jail(&mut self, primary: Rect, _screen: (u16, u16)) -> Result<()> {
        let primary = native_rect(&primary);
        self.keep_pointer_in(vec![primary], primary);
        Ok(())
    }

    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        _blocked_rects: &[Rect],
        _screen: (u16, u16),
    ) -> Result<()> {
        if policy == PointerPolicy::Disabled {
            self.disable_pointer_jail();
            return Ok(());
        }
        let primary = native_rect(&primary);
        let allowed = if policy == PointerPolicy::BlockPosterOutputs && !allowed_rects.is_empty() {
            allowed_rects.iter().map(native_rect).collect()
        } else {
            vec![primary]
        };
        self.keep_pointer_in(allowed, primary);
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

    fn set_pointer_guard(&mut self, guard: PointerGuard) {
        self.pointer_guard = guard;
    }

    fn disable_pointer_jail(&mut self) {
        self.jail_active = false;
        self.jail_allowed.clear();
        self.sync_pointer_guard();
    }

    fn poll_pointer_jail(&mut self) {
        if !self.jail_active {
            return;
        }
        // The user can give or take the permission at any time.
        if self.jail_strict != self.can_be_strict() {
            self.sync_pointer_guard();
        }
        // Another app can move the pointer without a movement of the mouse.
        let _ = clamp_pointer_if_outside(&self.jail_allowed, self.jail_fallback);
    }

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        let keeper = self
            .main_host
            .as_ref()
            .and_then(MacOsHostHandle::pointer_keeper);
        let kind = match keeper {
            _ if !self.jail_active => JailBackendKind::Disabled,
            Some(PointerKeeper::EventTap) => JailBackendKind::MacOsEventTap,
            Some(PointerKeeper::Follower) => JailBackendKind::MacOsPointerReturn,
            None => JailBackendKind::Polling,
        };
        (self.jail_active, kind, self.jail_allowed.len())
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.poster_window_outputs().is_empty()
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        if let Some(ref host) = self.main_host {
            let active = host.active_poster_outputs();
            if !active.is_empty() {
                return active;
            }
        }
        self.fallback_poster_host.active_outputs()
    }

    fn shutdown(&mut self) {
        self.disable_pointer_jail();
        self.close_all_poster_windows();
        // Normally the mirror has already ended; this covers a shutdown in which that failed.
        if let Some(before) = self.layout_before_mirror.take() {
            if capture_display_snapshot().map_or(true, |now| now.has_mirrored_displays()) {
                if let Err(err) = restore_display_snapshot(&before) {
                    error!(error = %err, "The layout from before mirroring is not back exactly");
                }
            }
        }
        self.composed_png_cache.clear();
        if let Some(ref host) = self.main_host {
            host.request_stop();
        }
    }
}
