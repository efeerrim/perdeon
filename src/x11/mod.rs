pub mod randr;
pub mod types;
pub mod window;
pub mod xfixes;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use tracing::{debug, info, warn};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as XProtoExt;
use x11rb::rust_connection::RustConnection;

use crate::config::{PointerPolicy, PosterConfig, WindowMode};
use crate::core::backend::ScreensDisturbed;
pub use crate::core::backend::{DisplayBackend, PendingArtworkJob};
use crate::jail::PointerJail;
use crate::poster::{ArtworkSignature, ComposedPoster};
use crate::x11::randr::{
    apply_layout_with_hook, query_topology, select_randr_events, set_randr_events, LayoutPlan,
    RandrError,
};
use crate::x11::types::{JailBackendKind, Rect, ScreenTopology};
use crate::x11::window::{
    evacuate_window_to_primary, is_evacuable_foreign_window, list_ewmh_client_windows,
    query_window_root_rect, set_root_window_guard, PosterWindow, PosterWindowSpec, WindowAtoms,
    X11PixelFormat,
};

/// X11 ortam gereksinimlerini doğrular; Wayland veya eksik `DISPLAY` durumunda net hata verir.
pub fn ensure_x11_environment() -> Result<()> {
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|v| !v.is_empty())
        .is_some()
        || std::env::var_os("XDG_SESSION_TYPE")
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case(OsStr::new("wayland")));

    if has_wayland {
        bail!(
            "Perdeon X11 arka ucu X11 gerektirir; Wayland oturumu algılandı (WAYLAND_DISPLAY/XDG_SESSION_TYPE=wayland)."
        );
    }

    if std::env::var_os("DISPLAY")
        .filter(|v| !v.is_empty())
        .is_none()
    {
        bail!("Perdeon X11 arka ucu X11 gerektirir; DISPLAY ortam değişkeni tanımlı değil.");
    }

    Ok(())
}

/// Gerçek `x11rb` tabanlı saf Rust X11 arka ucu.
pub struct X11Backend {
    conn: Arc<RustConnection>,
    screen_num: usize,
    root: u32,
    atoms: WindowAtoms,
    pixel_format: X11PixelFormat,
    windows: HashMap<String, PosterWindow>,
    /// Oluşturulmuş poster imzaları önbelleği (boyut -> son başarıyla yüklenmiş imza).
    cached_posters: HashMap<(u16, u16), ComposedPoster>,
    /// Tracks background compose jobs currently in flight so 2s housekeeping never spawns duplicates.
    in_flight_artwork: HashMap<(u16, u16), (ArtworkSignature, Instant)>,
    /// Per-window evacuation cooldown preventing `ConfigureNotify` event storms.
    evac_cooldown: HashMap<u32, Instant>,
    jail: PointerJail,
    randr_events_enabled: bool,
    strict_guard_enabled: bool,
    evacuate_windows: bool,
    primary_rect: Option<Rect>,
}

impl X11Backend {
    pub fn connect(listen_randr: bool) -> Result<Self> {
        ensure_x11_environment()?;

        let (conn, screen_num) = RustConnection::connect(None)
            .context("X11 sunucusuna bağlanılamadı (DISPLAY erişilebilir mi?)")?;
        let conn = Arc::new(conn);
        let root = conn.setup().roots[screen_num].root;
        let atoms = WindowAtoms::intern(&conn).context("X11 EWMH atomları yüklenemedi")?;
        let pixel_format =
            X11PixelFormat::from_root(&conn, screen_num).context("X11 görsel formatı okunamadı")?;

        let randr_events_enabled = if listen_randr {
            match select_randr_events(&conn, root) {
                Ok(()) => true,
                Err(err) => {
                    warn!(error = %err, "RandR olay dinleme başlatılamadı; 2 sn tarama yedeği kullanılacak");
                    false
                }
            }
        } else {
            false
        };

        let xfixes_supported = xfixes::supports_pointer_barriers(&conn);
        let jail = PointerJail::new(xfixes_supported);

        Ok(Self {
            conn,
            screen_num,
            root,
            atoms,
            pixel_format,
            windows: HashMap::new(),
            cached_posters: HashMap::new(),
            in_flight_artwork: HashMap::new(),
            evac_cooldown: HashMap::new(),
            jail,
            randr_events_enabled,
            strict_guard_enabled: false,
            evacuate_windows: false,
            primary_rect: None,
        })
    }

    pub fn connection(&self) -> Arc<RustConnection> {
        Arc::clone(&self.conn)
    }

    pub fn randr_events_enabled(&self) -> bool {
        self.randr_events_enabled
    }

    pub fn needs_jail_polling(&self) -> bool {
        self.jail.needs_polling()
    }

    fn is_own_window(&self, window_id: u32) -> bool {
        self.windows.values().any(|w| w.window_id == window_id)
    }

    /// Handles X11 window events:
    /// - `Expose`: redraws from server-side Pixmap.
    /// - `ConfigureNotify`: enforces poster geometry if WM displaced it, OR guards against foreign
    ///   windows landing on poster displays in `ProtectionMode::Strict`.
    /// - `MapNotify`: guards against newly opened dialogs/apps appearing on poster displays in strict mode.
    /// - `EnterNotify`: immediately clamps pointer back to allowed displays on touchscreen/tablet taps.
    pub fn handle_window_event(&mut self, event: &x11rb::protocol::Event) {
        match event {
            x11rb::protocol::Event::Expose(ev) if ev.count == 0 => {
                for win in self.windows.values() {
                    if win.window_id == ev.window {
                        let _ = win.redraw(&self.conn);
                    }
                }
            }
            x11rb::protocol::Event::EnterNotify(ev) => {
                if self.is_own_window(ev.event) && self.jail.is_active() {
                    debug!(
                        window = ev.event,
                        x = ev.root_x,
                        y = ev.root_y,
                        "İmleç/dokunmatik poster penceresine girdi; izinli ekrana geri alınıyor"
                    );
                    self.jail.clamp_on_poster_enter(&self.conn, self.root);
                }
            }
            x11rb::protocol::Event::ConfigureNotify(ev) => {
                if let Some(win) = self.windows.values().find(|w| w.window_id == ev.window) {
                    let moved = ev.x != win.geometry.x
                        || ev.y != win.geometry.y
                        || ev.width != win.geometry.width
                        || ev.height != win.geometry.height;
                    if moved {
                        debug!(
                            output = %win.output_name,
                            actual = format!("{}x{}{:+}{:+}", ev.width, ev.height, ev.x, ev.y),
                            expected = %win.geometry,
                            "Pencere yöneticisi poster penceresini kaydırdı; konum geri yükleniyor"
                        );
                        let _ = win.enforce_geometry(&self.conn, self.root, &self.atoms);
                    }
                } else if self.strict_guard_enabled && !self.windows.is_empty() {
                    self.guard_foreign_window(ev.window);
                }
            }
            x11rb::protocol::Event::MapNotify(ev)
                if self.strict_guard_enabled
                    && !self.windows.is_empty()
                    && !self.is_own_window(ev.window) =>
            {
                self.guard_foreign_window(ev.window);
            }
            _ => {}
        }
    }

    /// Resolves a root-child event window (which may be a reparenting WM frame like Muffin/XFWM4/Marco)
    /// to the real EWMH client window inside it, if present.
    fn resolve_evacuable_client(&self, window_id: u32) -> u32 {
        let clients = list_ewmh_client_windows(&self.conn, self.root, &self.atoms);
        if clients.is_empty() || clients.contains(&window_id) {
            return window_id;
        }
        if let Ok(cookie) = self.conn.query_tree(window_id) {
            if let Ok(reply) = cookie.reply() {
                for child in reply.children {
                    if clients.contains(&child) {
                        return child;
                    }
                }
            }
        }
        window_id
    }

    /// Sweeps all existing EWMH client windows sitting on poster outputs when strict guard turns on.
    fn sweep_existing_foreign_windows(&mut self) {
        if !self.strict_guard_enabled || self.windows.is_empty() {
            return;
        }
        // The cooldown is there for event storms. A sweep runs once, and a window it skips would stay
        // hidden under the poster.
        self.evac_cooldown.clear();
        let clients = list_ewmh_client_windows(&self.conn, self.root, &self.atoms);
        for win_id in clients {
            if !self.is_own_window(win_id) {
                self.guard_foreign_window(win_id);
            }
        }
    }

    fn guard_foreign_window(&mut self, window_id: u32) {
        if window_id == self.root || self.is_own_window(window_id) {
            return;
        }
        let target_win = self.resolve_evacuable_client(window_id);
        if target_win == self.root || self.is_own_window(target_win) {
            return;
        }
        let Some(win_rect) = query_window_root_rect(&self.conn, self.root, target_win) else {
            return;
        };
        let (cx, cy) = win_rect.center();
        let on_poster = self
            .windows
            .values()
            .find(|pw| pw.geometry.contains(cx, cy) || pw.geometry.intersection_area(win_rect) > 0);
        let Some(poster_win) = on_poster else {
            return;
        };

        // Always keep strict poster raised above stray foreign windows.
        let _ = poster_win.raise_above(&self.conn);
        let poster_contains_center = poster_win.geometry.contains(cx, cy);
        let poster_output_name = poster_win.output_name.clone();

        if self.evacuate_windows {
            if let Some(primary) = self.primary_rect {
                // Only evacuate windows whose center actually sits on a poster display (avoid fighting
                // slightly overlapping normal windows centered on the primary monitor), with 500ms
                // per-window cooldown to avoid ConfigureNotify storms.
                let now = Instant::now();
                if self
                    .evac_cooldown
                    .get(&target_win)
                    .is_some_and(|t| now.saturating_duration_since(*t) < Duration::from_millis(500))
                {
                    return;
                }
                if poster_contains_center
                    && is_evacuable_foreign_window(&self.conn, &self.atoms, target_win)
                {
                    if self.evac_cooldown.len() > 64 {
                        self.evac_cooldown.retain(|_, t| {
                            now.saturating_duration_since(*t) < Duration::from_secs(5)
                        });
                    }
                    self.evac_cooldown.insert(target_win, now);
                    debug!(
                        window = target_win,
                        output = %poster_output_name,
                        "Strict koruma: poster ekranındaki yabancı pencere birincil ekrana taşınıyor"
                    );
                    let _ = evacuate_window_to_primary(
                        &self.conn,
                        self.root,
                        &self.atoms,
                        target_win,
                        win_rect,
                        primary,
                    );
                }
            }
        }
    }

    fn get_or_compose_poster(
        &mut self,
        width: u16,
        height: u16,
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<&ComposedPoster> {
        let key = (width, height);
        let current_sig = ArtworkSignature::capture(poster_cfg);

        let needs_rebuild = force_redraw
            || match self.cached_posters.get(&key) {
                Some(cached) => cached.signature != current_sig || cached.rgba().is_empty(),
                None => true,
            };

        if needs_rebuild {
            let composed = crate::poster::compose_poster(
                u32::from(width),
                u32::from(height),
                poster_cfg,
                current_sig,
            )?;
            self.cached_posters.insert(key, composed);
        }

        self.cached_posters
            .get(&key)
            .context("Poster önbelleği okunamadı")
    }

    fn release_cpu_pixel_buffers(&mut self) {
        for cached in self.cached_posters.values_mut() {
            cached.release_rgba_buffer();
        }
    }

    /// Maps posters again that are not visible. A window manager that is still starting can lose the
    /// first request, and "show desktop" iconifies the poster like any other window.
    fn remap_hidden_windows(&self) {
        for win in self.windows.values() {
            if !win.is_viewable(&self.conn) {
                debug!(output = %win.output_name, window = win.window_id, "Poster is not mapped; mapping it again");
                if let Err(err) = win.remap(&self.conn, self.root, &self.atoms) {
                    warn!(output = %win.output_name, error = %err, "Poster could not be mapped again");
                }
            }
        }
    }

    fn cleanup_stale_windows(&mut self, targets: &[(String, Rect)]) {
        let target_names: Vec<&str> = targets.iter().map(|(n, _)| n.as_str()).collect();
        let stale: Vec<String> = self
            .windows
            .keys()
            .filter(|name| !target_names.contains(&name.as_str()))
            .cloned()
            .collect();
        for name in stale {
            if let Some(win) = self.windows.remove(&name) {
                win.destroy(&self.conn);
            }
        }
        let needed_dims: Vec<(u16, u16)> =
            targets.iter().map(|(_, g)| (g.width, g.height)).collect();
        self.cached_posters
            .retain(|dims, _| needed_dims.contains(dims));
        self.in_flight_artwork
            .retain(|dims, _| needed_dims.contains(dims));
    }
}

fn solid_rgba(width: u16, height: u16, rgba_px: [u8; 4]) -> Vec<u8> {
    let total_pixels = usize::from(width) * usize::from(height);
    let mut buf = Vec::with_capacity(total_pixels * 4);
    for _ in 0..total_pixels {
        buf.extend_from_slice(&rgba_px);
    }
    buf
}

impl DisplayBackend for X11Backend {
    fn monitor_identity(&self, name: &str) -> Option<String> {
        crate::platform::monitor::identity(name)
    }

    fn query_topology(&mut self) -> Result<ScreenTopology> {
        query_topology(&self.conn, self.root).map_err(Into::into)
    }

    fn apply_layout_for_mirror(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        let conn = Arc::clone(&self.conn);
        let root = self.root;
        let windows_to_close = &mut self.windows;

        let changed = apply_layout_with_hook(&conn, root, plan, || {
            for (_, win) in windows_to_close.drain() {
                win.destroy(&conn);
            }
        });
        changed.map_err(|err| match err {
            RandrError::RolledBack(err) => ScreensDisturbed::mark((*err).into()),
            err => err.into(),
        })
    }

    fn apply_layout_for_poster(
        &mut self,
        _topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        apply_layout_with_hook(&self.conn, self.root, plan, || {}).map_err(Into::into)
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<()> {
        self.cleanup_stale_windows(targets);
        self.remap_hidden_windows();
        let current_sig = ArtworkSignature::capture(poster_cfg);

        for (output_name, geom) in targets {
            let needs_recreate = match self.windows.get(output_name) {
                None => true,
                Some(existing) => {
                    existing.geometry != *geom
                        || existing.window_mode != poster_cfg.window_mode
                        || existing.protection_mode != poster_cfg.protection_mode
                }
            };

            let artwork_changed = force_redraw
                || self
                    .cached_posters
                    .get(&(geom.width, geom.height))
                    .map_or(true, |c| c.signature != current_sig);

            if !needs_recreate && !artwork_changed {
                continue;
            }

            let rgba = match self.get_or_compose_poster(
                geom.width,
                geom.height,
                poster_cfg,
                force_redraw || needs_recreate,
            ) {
                Ok(composed) => composed.rgba().to_vec(),
                Err(err) => {
                    if !needs_recreate {
                        return Err(err);
                    }
                    warn!(
                        output = %output_name,
                        error = %err,
                        "Poster görseli okunamadı; geçici olarak background_color perdesi çiziliyor"
                    );
                    solid_rgba(geom.width, geom.height, poster_cfg.background_color.rgba())
                }
            };

            if needs_recreate {
                let spec = PosterWindowSpec {
                    screen_num: self.screen_num,
                    atoms: &self.atoms,
                    pixel_format: &self.pixel_format,
                    output_name,
                    geometry: *geom,
                    window_mode: poster_cfg.window_mode,
                    protection_mode: poster_cfg.protection_mode,
                };
                let win = PosterWindow::create(&self.conn, &spec, &rgba)?;
                if let Some(old) = self.windows.insert(output_name.clone(), win) {
                    old.destroy(&self.conn);
                }
            } else if let Some(win) = self.windows.get_mut(output_name) {
                win.update_image(&self.conn, &self.pixel_format, &rgba)?;
                info!(output = %output_name, "Poster görüntüsü dosya değişikliği nedeniyle yeniden çizildi");
            }
        }

        self.release_cpu_pixel_buffers();
        Ok(())
    }

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        // Fast path: if no image files are configured (solid-color curtain only), map instantaneous
        // background_pixel windows with zero 4K pixel allocation!
        if poster_cfg.background.trim().is_empty() && poster_cfg.logo_path().is_none() {
            self.cleanup_stale_windows(targets);
            self.remap_hidden_windows();
            let current_sig = ArtworkSignature::capture(poster_cfg);
            let mut created_any = false;
            // The cache is per size. Two same-size outputs both need the new colour.
            self.cached_posters
                .retain(|_, c| c.signature == current_sig);
            let mut changed_sizes = Vec::new();
            for (output_name, geom) in targets {
                let needs_recreate = match self.windows.get(output_name) {
                    None => true,
                    Some(existing) => {
                        existing.geometry != *geom
                            || existing.window_mode != poster_cfg.window_mode
                            || existing.protection_mode != poster_cfg.protection_mode
                    }
                };
                let artwork_changed = force_redraw
                    || self
                        .cached_posters
                        .get(&(geom.width, geom.height))
                        .map_or(true, |c| c.signature != current_sig);
                if !needs_recreate && !artwork_changed {
                    continue;
                }
                changed_sizes.push((geom.width, geom.height));
                if !needs_recreate {
                    if let Some(win) = self.windows.get_mut(output_name) {
                        win.update_solid(
                            &self.conn,
                            &self.pixel_format,
                            poster_cfg.background_color.rgba(),
                        )?;
                        continue;
                    }
                }
                let spec = PosterWindowSpec {
                    screen_num: self.screen_num,
                    atoms: &self.atoms,
                    pixel_format: &self.pixel_format,
                    output_name,
                    geometry: *geom,
                    window_mode: poster_cfg.window_mode,
                    protection_mode: poster_cfg.protection_mode,
                };
                let win = PosterWindow::create_solid(
                    &self.conn,
                    &spec,
                    poster_cfg.background_color.rgba(),
                )?;
                if let Some(old) = self.windows.insert(output_name.clone(), win) {
                    old.destroy(&self.conn);
                }
                created_any = true;
            }
            for (width, height) in changed_sizes {
                self.cached_posters.insert(
                    (width, height),
                    ComposedPoster::from_signature_only(
                        u32::from(width),
                        u32::from(height),
                        current_sig.clone(),
                    ),
                );
            }
            if created_any && self.strict_guard_enabled {
                self.sweep_existing_foreign_windows();
            }
            return Ok(Vec::new());
        }

        self.cleanup_stale_windows(targets);
        self.remap_hidden_windows();
        let current_sig = ArtworkSignature::capture(poster_cfg);
        let now = Instant::now();
        let mut jobs: Vec<PendingArtworkJob> = Vec::new();
        let mut created_any = false;

        for (output_name, geom) in targets {
            let needs_recreate = match self.windows.get(output_name) {
                None => true,
                Some(existing) => {
                    existing.geometry != *geom
                        || existing.window_mode != poster_cfg.window_mode
                        || existing.protection_mode != poster_cfg.protection_mode
                }
            };

            let dims = (geom.width, geom.height);
            let artwork_changed = force_redraw
                || self
                    .cached_posters
                    .get(&dims)
                    .map_or(true, |c| c.signature != current_sig);

            if needs_recreate {
                // Map the opaque replacement before retiring the previous curtain.
                // The new window has no picture yet. If loading it fails now, it is tried again.
                self.cached_posters.remove(&dims);
                let spec = PosterWindowSpec {
                    screen_num: self.screen_num,
                    atoms: &self.atoms,
                    pixel_format: &self.pixel_format,
                    output_name,
                    geometry: *geom,
                    window_mode: poster_cfg.window_mode,
                    protection_mode: poster_cfg.protection_mode,
                };
                let win = PosterWindow::create_solid(
                    &self.conn,
                    &spec,
                    poster_cfg.background_color.rgba(),
                )?;
                if let Some(old) = self.windows.insert(output_name.clone(), win) {
                    old.destroy(&self.conn);
                }
                created_any = true;
            }

            let already_in_flight = !force_redraw
                && self
                    .in_flight_artwork
                    .get(&dims)
                    .is_some_and(|(sig, started)| {
                        sig == &current_sig
                            && now.saturating_duration_since(*started) < Duration::from_secs(15)
                    });

            if (needs_recreate || artwork_changed)
                && !already_in_flight
                && !jobs
                    .iter()
                    .any(|j| j.width == geom.width && j.height == geom.height)
            {
                self.in_flight_artwork
                    .insert(dims, (current_sig.clone(), now));
                jobs.push(PendingArtworkJob {
                    width: geom.width,
                    height: geom.height,
                    poster_cfg: poster_cfg.clone(),
                    signature: current_sig.clone(),
                });
            }
        }

        if created_any && self.strict_guard_enabled {
            self.sweep_existing_foreign_windows();
        }

        Ok(jobs)
    }

    fn apply_composed_poster(&mut self, mut composed: ComposedPoster) -> Result<()> {
        let dims = (composed.width as u16, composed.height as u16);
        self.in_flight_artwork.remove(&dims);
        let rgba = composed.rgba();
        for win in self.windows.values_mut() {
            if win.geometry.width == dims.0 && win.geometry.height == dims.1 {
                win.update_image(&self.conn, &self.pixel_format, rgba)?;
                if composed.frame.is_none() {
                    win.free_spare(&self.conn);
                    info!(output = %win.output_name, "Poster görüntüsü arka plan işçisinden atomik olarak güncellendi");
                }
            }
        }
        composed.release_rgba_buffer();
        self.cached_posters.insert(dims, composed);
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.in_flight_artwork.clear();
        for (_, win) in self.windows.drain() {
            win.destroy(&self.conn);
        }
    }

    fn enable_pointer_jail(&mut self, primary: Rect, screen: (u16, u16)) -> Result<()> {
        self.jail.enable(&self.conn, self.root, primary, screen);
        Ok(())
    }

    fn enable_pointer_jail_with_policy(
        &mut self,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        screen: (u16, u16),
    ) -> Result<()> {
        self.jail.enable_with_policy(
            &self.conn,
            self.root,
            policy,
            primary,
            allowed_rects,
            blocked_rects,
            screen,
        );
        Ok(())
    }

    fn rearm_pointer_jail(&mut self, primary: Rect, screen: (u16, u16)) -> Result<()> {
        self.jail
            .force_rearm(&self.conn, self.root, primary, screen);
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
        self.jail.force_rearm_with_policy(
            &self.conn,
            self.root,
            policy,
            primary,
            allowed_rects,
            blocked_rects,
            screen,
        );
        Ok(())
    }

    fn disable_pointer_jail(&mut self) {
        self.jail.disable(&self.conn);
    }

    fn poll_pointer_jail(&mut self) {
        self.jail.poll_clamp(&self.conn, self.root);
    }

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        (
            self.jail.is_active(),
            self.jail.backend(),
            self.jail.barrier_count(),
        )
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.windows.is_empty()
    }

    fn backup_windows(&self) -> Vec<(u32, Rect)> {
        let mut windows: Vec<_> = self
            .windows
            .values()
            .map(|w| (w.window_id, w.geometry))
            .collect();
        windows.sort_unstable_by_key(|(id, _)| *id);
        windows
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .windows
            .iter()
            .filter(|(_, win)| win.is_viewable(&self.conn))
            .map(|(name, _)| name.clone())
            .collect();
        names.sort();
        names
    }

    fn set_window_guard(&mut self, strict: bool, evacuate: bool, primary: Option<Rect>) {
        let newly_enabled =
            (strict && !self.strict_guard_enabled) || (evacuate && !self.evacuate_windows);
        self.evacuate_windows = evacuate;
        self.primary_rect = primary;
        if self.strict_guard_enabled != strict {
            if let Err(err) = set_root_window_guard(&self.conn, self.root, strict) {
                warn!(error = %err, "Kök pencere strict koruma dinleyicisi güncellenemedi");
            } else {
                self.strict_guard_enabled = strict;
            }
        }
        if newly_enabled && self.strict_guard_enabled {
            self.sweep_existing_foreign_windows();
        }
    }

    fn set_randr_events_enabled(&mut self, enabled: bool) -> bool {
        if self.randr_events_enabled == enabled {
            return self.randr_events_enabled;
        }
        match set_randr_events(&self.conn, self.root, enabled) {
            Ok(()) => {
                self.randr_events_enabled = enabled;
                info!(enabled, "RandR olay dinleme durumu canlı güncellendi");
            }
            Err(err) => {
                warn!(error = %err, "RandR olay dinleme durumu güncellenemedi");
                self.randr_events_enabled = false;
            }
        }
        self.randr_events_enabled
    }

    fn shutdown(&mut self) {
        self.set_window_guard(false, false, None);
        self.disable_pointer_jail();
        self.close_all_poster_windows();
        let _ = self.conn.flush();
    }
}

/// Bağlı monitörleri hızlıca listelemek için tek seferlik X11 sorgusu.
pub fn query_monitors_once() -> Result<ScreenTopology> {
    ensure_x11_environment()?;
    let (conn, screen_num) =
        RustConnection::connect(None).context("X11 sunucusuna bağlanılamadı")?;
    let root = conn.setup().roots[screen_num].root;
    query_topology(&conn, root).map_err(Into::into)
}

/// X11 pencere modu için açıklamalı etiket (durum / günlüklerde kullanılır).
pub const fn window_mode_name(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::EwmhBelow => "ewmh-below",
        WindowMode::StrictAbove => "strict-above",
        WindowMode::Desktop => "desktop",
        WindowMode::Override => "override",
    }
}
