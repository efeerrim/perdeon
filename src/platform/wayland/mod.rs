//! Native Linux Wayland display backend (`DisplayBackend` implementation).
//!
//! Architecture & honesty policy:
//! - Never treats XWayland as native Wayland.
//! - Uses official Wayland protocols (`zwlr_output_management_v1`, `zwlr_layer_shell_v1`,
//!   `wl_output`, `wl_shm`) first, with optional decoupled compositor adapters for Hyprland IPC,
//!   Sway IPC, GNOME Mutter `org.gnome.Mutter.DisplayConfig`, and KDE `kscreen-doctor`.
//! - Global pointer confinement is intentionally NOT faked on Wayland: `jail_status()` always
//!   reports `JailBackendKind::Unsupported` honestly.

pub mod compositors;
mod motion;
pub mod protocol;

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use tracing::{info, warn};
use wayland_client::Connection;

use crate::config::PosterConfig;
use crate::core::backend::{DisplayBackend, PendingArtworkJob};
use crate::core::capabilities::{classify_wayland_compositor, DisplayServerKind};
use crate::core::types::{
    DisplaySnapshot, JailBackendKind, LayoutPlan, OutputInfo, OutputPlan, Rect, ScreenTopology,
};
use crate::poster::{compose_poster, ArtworkSignature, ComposedPoster, PosterError};

pub use protocol::{probe_wayland_globals, WaylandGlobalProbe};

/// Queries live Wayland monitor topology using the highest-fidelity native source available.
pub fn query_monitors_once() -> Result<ScreenTopology> {
    let probe = probe_wayland_globals();
    if !probe.connected {
        let disp = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "(unset)".into());
        bail!(
            "Could not connect to Wayland compositor (WAYLAND_DISPLAY={disp}). \
             If no Wayland compositor socket is running, switch to an X11 session."
        );
    }

    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let hypr = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    let sway = std::env::var("SWAYSOCK").ok();
    let kind = classify_wayland_compositor(
        desktop.as_deref(),
        hypr.as_deref(),
        sway.as_deref(),
        probe.has_wlr_output_management,
    );

    query_for_kind(kind, &probe)
}

fn query_for_kind(kind: DisplayServerKind, probe: &WaylandGlobalProbe) -> Result<ScreenTopology> {
    match kind {
        DisplayServerKind::WaylandWlroots => {
            if compositors::hyprland_socket_path().is_some() {
                if let Ok(t) = compositors::query_hyprland_topology() {
                    return Ok(t);
                }
            }
            if std::env::var_os("SWAYSOCK").is_some() {
                if let Ok(t) = compositors::query_sway_topology() {
                    return Ok(t);
                }
            }
            if probe.has_wlr_output_management {
                if let Ok(t) = protocol::query_wlr_topology() {
                    return Ok(t);
                }
            }
            protocol::query_wl_output_topology()
        }
        DisplayServerKind::WaylandMutter => {
            compositors::query_mutter_topology().or_else(|_| protocol::query_wl_output_topology())
        }
        DisplayServerKind::WaylandKwin => compositors::query_kscreen_topology().or_else(|_| {
            if probe.has_wlr_output_management {
                protocol::query_wlr_topology()
            } else {
                protocol::query_wl_output_topology()
            }
        }),
        DisplayServerKind::WaylandCinnamon | DisplayServerKind::WaylandGeneric => {
            if probe.has_wlr_output_management {
                protocol::query_wlr_topology().or_else(|_| protocol::query_wl_output_topology())
            } else {
                protocol::query_wl_output_topology()
            }
        }
        _ => protocol::query_wl_output_topology(),
    }
}

/// Asks only the best source of this session, without falling back to a poorer one.
fn query_native(kind: DisplayServerKind, probe: &WaylandGlobalProbe) -> Result<ScreenTopology> {
    match kind {
        DisplayServerKind::WaylandWlroots if compositors::hyprland_socket_path().is_some() => {
            compositors::query_hyprland_topology()
        }
        DisplayServerKind::WaylandWlroots if std::env::var_os("SWAYSOCK").is_some() => {
            compositors::query_sway_topology()
        }
        DisplayServerKind::WaylandKwin => compositors::query_kscreen_topology(),
        _ if probe.has_wlr_output_management => protocol::query_wlr_topology(),
        _ => protocol::query_wl_output_topology(),
    }
}

/// Every active output with its place and whether it is the primary one.
type Arrangement = Vec<(String, Rect, bool)>;

fn arrangement_of(topology: &ScreenTopology) -> Arrangement {
    let place = |o: &OutputInfo| Some((o.name.clone(), o.geometry?, o.is_primary));
    topology.outputs.iter().filter_map(place).collect()
}

/// A picture that is being composed on a thread of its own.
struct Composing {
    size: (u16, u16),
    signature: ArtworkSignature,
    result: mpsc::Receiver<Result<ComposedPoster, PosterError>>,
}

/// Native Linux Wayland `DisplayBackend`.
pub struct WaylandBackend {
    kind: DisplayServerKind,
    probe: WaylandGlobalProbe,
    /// Carries no objects; it only tells whether the compositor is still there.
    session: Connection,
    layer_shell: Option<protocol::LayerShellManager>,
    gnome_curtain: Option<compositors::GnomeCurtainClient>,
    /// Whether the best source for the layout has answered yet. From then on nothing else is asked.
    native_answered: bool,
    /// Scales of GNOME monitors as they were seen last, see `MutterDisplayState::own_scales`.
    own_scales: HashMap<String, f64>,
    composed_cache: HashMap<(u16, u16), ComposedPoster>,
    composing: Vec<Composing>,
    /// The arrangement that was read last, and the one `last_targets` were chosen from.
    arrangement: Arrangement,
    targets_arrangement: Arrangement,
    last_targets: Vec<(String, Rect)>,
    last_poster_cfg: Option<PosterConfig>,
}

impl WaylandBackend {
    pub fn connect() -> Result<Self> {
        let probe = probe_wayland_globals();
        if !probe.connected {
            let disp = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "(unset)".into());
            bail!(
                "Wayland oturumuna bağlanılamadı (WAYLAND_DISPLAY={disp}). \
                 Çalışan bir Wayland compositor soketi yoksa X11 oturumunu kullanın."
            );
        }

        let session =
            Connection::connect_to_env().context("Could not connect to Wayland compositor")?;

        let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
        let hypr = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
        let sway = std::env::var("SWAYSOCK").ok();
        let kind = classify_wayland_compositor(
            desktop.as_deref(),
            hypr.as_deref(),
            sway.as_deref(),
            probe.has_wlr_output_management,
        );

        let layer_shell = if probe.has_layer_shell {
            match protocol::LayerShellManager::connect() {
                Ok(mgr) => Some(mgr),
                Err(err) => {
                    warn!(error = %err, "zwlr_layer_shell_v1 unavailable; poster surface degraded");
                    None
                }
            }
        } else {
            None
        };

        let gnome_curtain = if layer_shell.is_none() && kind == DisplayServerKind::WaylandMutter {
            match compositors::GnomeCurtainClient::connect() {
                Ok(client) => Some(client),
                Err(err) => {
                    warn!(error = %err, "GNOME Shell curtain extension cannot be used");
                    None
                }
            }
        } else {
            None
        };

        info!(
            compositor = ?kind,
            wlr_output_management = probe.has_wlr_output_management,
            layer_shell = layer_shell.is_some(),
            gnome_curtain_ext = gnome_curtain.as_ref().is_some_and(|c| c.is_available()),
            wl_outputs = probe.wl_output_count,
            "Connected native Linux Wayland backend"
        );

        Ok(Self {
            kind,
            probe,
            session,
            layer_shell,
            gnome_curtain,
            native_answered: false,
            own_scales: HashMap::new(),
            composed_cache: HashMap::new(),
            composing: Vec::new(),
            arrangement: Vec::new(),
            targets_arrangement: Vec::new(),
            last_targets: Vec::new(),
            last_poster_cfg: None,
        })
    }

    pub fn compositor_kind(&self) -> DisplayServerKind {
        self.kind
    }

    fn query_mutter(&mut self) -> Result<ScreenTopology> {
        let state = compositors::fetch_mutter_state()?;
        self.own_scales.extend(state.own_scales());
        Ok(compositors::convert_mutter_state_to_topology(&state))
    }

    fn remember_targets(&mut self, targets: &[(String, Rect)], poster_cfg: &PosterConfig) {
        self.last_targets = targets.to_vec();
        self.targets_arrangement = self.arrangement.clone();
        self.last_poster_cfg = Some(poster_cfg.clone());
    }

    /// Draws the curtains on whichever surface this session offers.
    fn paint(&mut self, targets: &[(String, Rect)], poster_cfg: &PosterConfig) -> Result<()> {
        if self.probe.has_layer_shell && self.layer_shell.is_none() {
            self.layer_shell = Some(protocol::LayerShellManager::connect()?);
        }
        if let Some(mgr) = &mut self.layer_shell {
            let painted = mgr.sync_targets(targets, poster_cfg, &self.composed_cache);
            if painted.is_err() && mgr.is_broken() {
                self.layer_shell = None; // the next refresh connects again
            }
            painted
        } else if let Some(ext) = &mut self.gnome_curtain {
            ext.sync_targets(targets, poster_cfg, &self.composed_cache)
        } else {
            Ok(())
        }
    }

    /// Composes pictures away from the thread that answers clients, because a file server that is
    /// gone may never answer. They are drawn with the next try, which follows as long as an output is
    /// not covered. A picture gets no second thread while one is at work.
    fn compose_apart(&mut self, jobs: Vec<PendingArtworkJob>) {
        for job in jobs {
            let size = (job.width, job.height);
            if self.composing.iter().any(|c| c.size == size) {
                continue;
            }
            let signature = job.signature.clone();
            let (sender, result) = mpsc::channel();
            let composer = thread::Builder::new().spawn(move || {
                let (width, height) = (job.width.into(), job.height.into());
                // Nobody listens any more if the poster has changed since.
                let _ = sender.send(compose_poster(
                    width,
                    height,
                    &job.poster_cfg,
                    job.signature,
                ));
            });
            match composer {
                Ok(_) => self.composing.push(Composing {
                    size,
                    signature,
                    result,
                }),
                Err(err) => warn!(error = %err, "The poster could not be composed"),
            }
        }
    }

    /// Takes over what `compose_apart` has finished, and returns why a picture could not be composed.
    /// Pictures of a poster that has changed since are dropped.
    fn collect_composed(&mut self, current: &ArtworkSignature) -> Option<PosterError> {
        let mut failure = None;
        let cache = &mut self.composed_cache;
        self.composing.retain(|c| {
            if c.signature != *current {
                return false;
            }
            match c.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => {}
                Ok(Ok(poster)) => {
                    cache.insert(c.size, poster);
                }
                Ok(Err(err)) => failure = Some(err),
            }
            false
        });
        failure
    }

    /// Changes the layout and reports success only after the compositor shows it. If it does not,
    /// the previous layout (`topology`) is put back.
    fn change_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        mirrored: bool,
        switch_off: &[String],
    ) -> Result<bool> {
        let result = match self.request_layout(topology, plan, mirrored, switch_off) {
            Ok(false) => return Ok(false),
            Ok(true) => self
                .await_layout(topology, plan, mirrored, switch_off)
                .map_err(crate::core::backend::ScreensDisturbed::mark),
            Err(err) => Err(err),
        };
        let Err(err) = result else {
            return Ok(true);
        };
        if let Some(previous) = plan_of(topology) {
            let were_off: Vec<String> = topology
                .outputs
                .iter()
                .filter(|o| o.geometry.is_none())
                .map(|o| o.name.clone())
                .collect();
            let live = self.query_topology();
            if live.is_ok_and(|live| {
                check_layout(topology, &live, &previous, false, &were_off).is_err()
            }) {
                warn!(error = %err, "Layout change failed; putting the previous layout back");
                if let Err(err) = self.request_layout(topology, &previous, false, &were_off) {
                    warn!(error = %err, "The previous layout could not be put back");
                }
            }
        }
        Err(err)
    }

    /// Asks the compositor for a layout. `Ok(false)` means that nothing had to change.
    fn request_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        mirrored: bool,
        switch_off: &[String],
    ) -> Result<bool> {
        match self.kind {
            DisplayServerKind::WaylandWlroots if compositors::hyprland_socket_path().is_some() => {
                if mirrored {
                    let (primary, names) = compositors::extract_mirror_targets(topology, plan);
                    compositors::apply_hyprland_mirror(&primary, &names, switch_off)
                } else {
                    compositors::apply_hyprland_layout(topology, plan, switch_off)
                }
            }
            DisplayServerKind::WaylandWlroots if std::env::var_os("SWAYSOCK").is_some() => {
                compositors::apply_sway_layout(topology, plan, switch_off)
            }
            DisplayServerKind::WaylandMutter => {
                compositors::apply_mutter_layout(topology, plan, mirrored, &self.own_scales)
            }
            DisplayServerKind::WaylandKwin => {
                if mirrored {
                    let (primary, names) = compositors::extract_mirror_targets(topology, plan);
                    compositors::apply_kscreen_mirror(&primary, &names, switch_off)
                } else {
                    compositors::apply_kscreen_layout(topology, plan, switch_off)
                }
            }
            DisplayServerKind::WaylandWlroots
            | DisplayServerKind::WaylandCinnamon
            | DisplayServerKind::WaylandGeneric
                if self.probe.has_wlr_output_management =>
            {
                protocol::configure_wlr_heads(topology, plan, switch_off)
            }
            _ => bail!(
                "Display layout switching is unsupported on {:?} (no zwlr_output_management_v1).",
                self.kind
            ),
        }
    }

    /// Waits until the compositor reports the requested layout.
    fn await_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        mirrored: bool,
        switch_off: &[String],
    ) -> Result<()> {
        let deadline = Instant::now() + LAYOUT_TIMEOUT;
        loop {
            let problem = match self.query_topology() {
                Ok(live) => match check_layout(topology, &live, plan, mirrored, switch_off) {
                    Ok(()) => return Ok(()),
                    Err(problem) => problem,
                },
                Err(err) => err.to_string(), // may pass while outputs are being rearranged
            };
            if Instant::now() >= deadline {
                bail!("The compositor accepted the new display layout but did not apply it: {problem}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// How long a compositor may take to report a layout it has accepted.
const LAYOUT_TIMEOUT: Duration = Duration::from_secs(2);

/// The layout described by `topology`.
fn plan_of(topology: &ScreenTopology) -> Option<LayoutPlan> {
    let snapshot = DisplaySnapshot::capture(topology);
    let outputs: Vec<OutputPlan> = snapshot
        .outputs
        .iter()
        .filter_map(|o| {
            let output = topology.find_output(&o.name)?;
            Some(OutputPlan {
                output_id: output.id,
                name: o.name.clone(),
                crtc: output.crtc?,
                x: o.x,
                y: o.y,
                mode_id: o.mode_id,
                width: o.width,
                height: o.height,
                rotation: o.rotation,
                is_primary: o.is_primary,
            })
        })
        .collect();
    let primary = outputs.iter().find(|o| o.is_primary).or(outputs.first())?;
    Some(LayoutPlan {
        screen_width: topology.screen_width,
        screen_height: topology.screen_height,
        primary_output_id: primary.output_id,
        outputs,
    })
}

/// Compares what the compositor reports (`live`) with a plan made for `topology`. The error says what
/// is still different.
pub fn check_layout(
    topology: &ScreenTopology,
    live: &ScreenTopology,
    plan: &LayoutPlan,
    mirrored: bool,
    switch_off: &[String],
) -> Result<(), String> {
    let area = |name: &str| live.find_output(name).and_then(|o| o.geometry);
    let (primary_name, mirrors) = if mirrored {
        compositors::extract_mirror_targets(topology, plan)
    } else {
        Default::default()
    };
    // GNOME and KWin move a layout so that it starts at 0,0; only the relative positions count.
    let top_left = |points: Vec<(i16, i16)>| {
        let left = points.iter().map(|p| p.0).min().unwrap_or(0);
        let top = points.iter().map(|p| p.1).min().unwrap_or(0);
        (i32::from(left), i32::from(top))
    };
    let planned_origin = top_left(plan.outputs.iter().map(|o| (o.x, o.y)).collect());
    let live_areas = plan.outputs.iter().filter_map(|o| area(&o.name));
    let live_origin = top_left(live_areas.map(|r| (r.x, r.y)).collect());
    let relative =
        |x: i16, y: i16, origin: (i32, i32)| (i32::from(x) - origin.0, i32::from(y) - origin.1);

    for target in &plan.outputs {
        let name = &target.name;
        let Some(rect) = area(name) else {
            return Err(format!("{name} is off"));
        };
        if mirrors.contains(name) {
            let source = area(&primary_name);
            if source.map(|s| (s.x, s.y)) != Some((rect.x, rect.y)) {
                return Err(format!("{name} does not mirror {primary_name}"));
            }
            continue;
        }
        if mirrored {
            continue; // the area of the primary may change with the common mode
        }
        if relative(rect.x, rect.y, live_origin) != relative(target.x, target.y, planned_origin) {
            return Err(format!(
                "{name} is at {},{} instead of {},{}",
                rect.x, rect.y, target.x, target.y
            ));
        }
        let output = live.find_output(name);
        if output.is_some_and(|o| o.rotation != target.rotation) {
            return Err(format!("{name} has the wrong rotation"));
        }
        let mut others = plan.outputs.iter().filter(|o| o.name != target.name);
        if others.any(|o| (o.x, o.y) == (target.x, target.y)) {
            continue; // they mirror each other, on GNOME with a mode all of them support
        }
        let wanted = topology
            .find_output(name)
            .and_then(|o| o.available_modes.iter().find(|m| m.id == target.mode_id));
        let current = output.and_then(|o| o.current_mode.as_ref());
        if let (Some(wanted), Some(current)) = (wanted, current) {
            if (wanted.width, wanted.height) != (current.width, current.height)
                || !compositors::same_refresh(wanted.refresh_hz, current.refresh_hz)
            {
                return Err(format!("{name} runs {current} instead of {wanted}"));
            }
        }
    }
    match switch_off.iter().find(|name| area(name).is_some()) {
        Some(name) => Err(format!("{name} is still on")),
        None => Ok(()),
    }
}

impl DisplayBackend for WaylandBackend {
    fn monitor_identity(&self, name: &str) -> Option<String> {
        crate::platform::monitor::identity(name)
    }

    fn query_topology(&mut self) -> Result<ScreenTopology> {
        // Keeps the list of visible curtains current, also while nothing is being painted.
        if let Some(mgr) = &mut self.layer_shell {
            let _ = mgr.read_events();
        } else if let Some(ext) = &mut self.gnome_curtain {
            ext.refresh();
        }
        let native = match self.kind {
            DisplayServerKind::WaylandMutter => self.query_mutter(),
            kind => query_native(kind, &self.probe),
        };
        // The other sources know neither the primary output nor mirrored ones, and they round scales.
        // Changing over to them would look like a new arrangement and could cover the main screen.
        let no_substitute = |err: &anyhow::Error| match self.kind {
            DisplayServerKind::WaylandMutter => true,
            DisplayServerKind::WaylandKwin => !compositors::is_missing_tool(err),
            _ => false,
        };
        let topology = match native {
            Ok(topology) => {
                self.native_answered = true;
                topology
            }
            Err(err) if self.native_answered || no_substitute(&err) => return Err(err),
            Err(_) => query_for_kind(self.kind, &self.probe)?,
        };
        self.arrangement = arrangement_of(&topology);
        Ok(topology)
    }

    fn apply_layout_for_mirror(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        match self.kind {
            DisplayServerKind::WaylandMutter | DisplayServerKind::WaylandKwin => {}
            DisplayServerKind::WaylandWlroots if compositors::hyprland_socket_path().is_some() => {}
            DisplayServerKind::WaylandWlroots => bail!(
                "Native output mirroring is unsupported on this wlroots compositor (only Hyprland exposes a native mirror IPC command; Sway/generic wlroots do not provide protocol-level mirroring)."
            ),
            _ => bail!(
                "Native output mirroring is unsupported on {:?} Wayland without compositor output-management mirroring API.",
                self.kind
            ),
        }
        // The mirror takes the scale of the primary output, not the one of an earlier mirror. Other
        // outputs that mirrored each other need theirs again.
        let (primary, mut group) = compositors::extract_mirror_targets(topology, plan);
        group.push(primary);
        self.own_scales.remove(&compositors::scale_key(&group));
        self.change_layout(topology, plan, true, &[])
    }

    fn apply_layout_for_poster(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
    ) -> Result<bool> {
        self.change_layout(topology, plan, false, &[])
    }

    fn restore_original_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        _mirrored: bool,
    ) -> Result<bool> {
        let switch_off: Vec<String> = topology
            .outputs
            .iter()
            .filter(|o| o.geometry.is_some() && !plan.outputs.iter().any(|p| p.name == o.name))
            .map(|o| o.name.clone())
            .collect();
        // The record does not say who mirrored whom, but those outputs had the same place.
        let changed = self.change_layout(topology, plan, false, &switch_off)?;
        if !changed {
            // Nothing to ask for is no proof that the layout is the recorded one.
            self.await_layout(topology, plan, false, &switch_off)?;
        }
        Ok(changed)
    }

    fn poster_surface_unavailable(&self) -> Option<String> {
        if self.probe.has_layer_shell {
            return None; // a lost connection is an ordinary error: painting connects again
        }
        match &self.gnome_curtain {
            Some(ext) if ext.is_available() => None,
            Some(_) => Some(
                "Poster curtains are unsupported on GNOME Wayland without the optional Perdeon GNOME Shell extension (perdeon-curtain@perdeon.dev), which is not enabled"
                    .to_string(),
            ),
            None => Some(format!(
                "Poster curtains are unsupported on {}: the compositor has no zwlr_layer_shell_v1",
                self.kind.as_str()
            )),
        }
    }

    fn supports_negative_origin(&self) -> bool {
        match self.kind {
            // Both refuse layouts that do not start at 0,0.
            DisplayServerKind::WaylandMutter | DisplayServerKind::WaylandKwin => false,
            DisplayServerKind::WaylandWlroots => true,
            _ => self.probe.has_wlr_output_management,
        }
    }

    /// GNOME and KDE tell which output is the primary one; elsewhere its position decides.
    fn primary_is_guessed(&self) -> bool {
        match self.kind {
            DisplayServerKind::WaylandMutter => false,
            DisplayServerKind::WaylandKwin => !self.native_answered,
            _ => true,
        }
    }

    fn primary_unknown(&self) -> Option<String> {
        (self.kind == DisplayServerKind::WaylandKwin && !self.native_answered).then(|| {
            "Only kscreen-doctor tells which monitor is the main one on KDE, and it is not \
             installed. Install it, or name the main monitor in general.primary"
                .to_string()
        })
    }

    fn known_scales(&self) -> BTreeMap<String, f64> {
        self.own_scales
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    fn recall_scales(&mut self, scales: &BTreeMap<String, f64>) {
        for (name, scale) in scales {
            self.own_scales.entry(name.clone()).or_insert(*scale);
        }
    }

    fn connection_lost(&self) -> Option<String> {
        let err = self.session.roundtrip().err()?;
        Some(format!(
            "Lost the connection to the Wayland compositor: {err}"
        ))
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<()> {
        self.remember_targets(targets, poster_cfg);
        let sig = ArtworkSignature::capture(poster_cfg);

        for (_, rect) in targets {
            let dim = (rect.width, rect.height);
            let needs_render = force_redraw
                || self
                    .composed_cache
                    .get(&dim)
                    .map_or(true, |c| c.signature != sig);
            if needs_render {
                let composed = compose_poster(
                    u32::from(rect.width),
                    u32::from(rect.height),
                    poster_cfg,
                    sig.clone(),
                )?;
                self.composed_cache.insert(dim, composed);
            }
        }

        self.paint(targets, poster_cfg)
    }

    fn sync_poster_windows_nonblocking(
        &mut self,
        targets: &[(String, Rect)],
        poster_cfg: &PosterConfig,
        force_redraw: bool,
    ) -> Result<Vec<PendingArtworkJob>> {
        self.remember_targets(targets, poster_cfg);
        let sig = ArtworkSignature::capture(poster_cfg);
        let failure = self.collect_composed(&sig);
        self.composed_cache.retain(|size, frame| {
            frame.signature == sig && targets.iter().any(|(_, r)| *size == (r.width, r.height))
        });
        let mut jobs = Vec::new();
        let mut seen_dims = Vec::new();

        for (_, rect) in targets {
            let dim = (rect.width, rect.height);
            let needs_render = force_redraw
                || self
                    .composed_cache
                    .get(&dim)
                    .map_or(true, |c| c.signature != sig);
            if needs_render && !seen_dims.contains(&dim) {
                seen_dims.push(dim);
                jobs.push(PendingArtworkJob {
                    width: rect.width,
                    height: rect.height,
                    poster_cfg: poster_cfg.clone(),
                    signature: sig.clone(),
                });
            }
        }

        // Paint immediate solid-color curtain on layer-shell or optional GNOME Shell surfaces
        // before background decode finishes.
        let Err(err) = self.paint(targets, poster_cfg) else {
            return Ok(jobs);
        };
        // No jobs can be handed out together with an error, and an output that cannot be covered
        // must not cost the others their picture.
        let covered = self.poster_window_outputs();
        jobs.retain(|job| {
            targets.iter().any(|(name, rect)| {
                covered.contains(name) && (rect.width, rect.height) == (job.width, job.height)
            })
        });
        self.compose_apart(jobs);
        Err(match failure {
            Some(failure) => anyhow!("{err}; {failure}"),
            None => err,
        })
    }

    fn supports_video_frames(&self) -> bool {
        self.layer_shell.is_some()
            || self
                .gnome_curtain
                .as_ref()
                .is_some_and(|ext| ext.streaming())
    }

    fn apply_composed_poster(&mut self, composed: ComposedPoster) -> Result<()> {
        let dim = (
            composed.width.min(u32::from(u16::MAX)) as u16,
            composed.height.min(u32::from(u16::MAX)) as u16,
        );
        if composed.frame.is_some() {
            if self.arrangement == self.targets_arrangement
                && self
                    .last_targets
                    .iter()
                    .any(|(_, r)| dim == (r.width, r.height))
            {
                if let (Some(layer), Some(cfg)) = (&mut self.layer_shell, &self.last_poster_cfg) {
                    let signature = composed.signature.clone();
                    self.composed_cache.insert(dim, composed);
                    layer.present_frame(
                        &self.last_targets,
                        cfg,
                        &self.composed_cache,
                        &signature,
                    )?;
                } else if let Some(ext) = &mut self.gnome_curtain {
                    ext.present(composed)?;
                }
            }
            return Ok(());
        }
        self.composed_cache.insert(dim, composed);
        let targets = self.last_targets.clone();
        match self.last_poster_cfg.clone() {
            Some(cfg) if !targets.is_empty() => {
                // Composing took a moment. If the layout has changed since, the old places may show
                // the main screen, and the picture waits until the daemon has chosen new ones.
                self.query_topology()?;
                if self.arrangement != self.targets_arrangement {
                    return Ok(());
                }
                self.paint(&targets, &cfg)
            }
            _ => Ok(()),
        }
    }

    fn close_all_poster_windows(&mut self) {
        if let Some(mgr) = &mut self.layer_shell {
            mgr.clear_all();
        }
        if let Some(ext) = &mut self.gnome_curtain {
            ext.clear_all();
        }
        self.last_targets.clear();
        self.composed_cache.clear();
    }

    fn enable_pointer_jail(&mut self, _primary: Rect, _screen: (u16, u16)) -> Result<()> {
        // Wayland security model forbids global cursor confinement from regular clients.
        Ok(())
    }

    fn disable_pointer_jail(&mut self) {}

    fn poll_pointer_jail(&mut self) {}

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        (false, JailBackendKind::Unsupported, 0)
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.poster_window_outputs().is_empty()
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        if let Some(mgr) = &self.layer_shell {
            let out = mgr.active_outputs();
            if !out.is_empty() {
                return out;
            }
        }
        if let Some(ext) = &self.gnome_curtain {
            return ext.active_outputs();
        }
        Vec::new()
    }

    fn shutdown(&mut self) {
        self.close_all_poster_windows();
        if let Some(ext) = &self.gnome_curtain {
            ext.remove_folder();
        }
        self.composed_cache.clear();
        self.composing.clear();
    }
}
