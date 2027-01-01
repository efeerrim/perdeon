//! Mode controller: decides when the display layout may change and what is drawn on it.
//!
//! Everything the layout policy needs lives in fields that answer three questions.
//!
//! What is known:
//! - `last_topology`: the layout as it was read back last, also after a change that failed. Whatever
//!   differs from it on the next look was changed by somebody else. Perdeon reads its own changes
//!   back before it returns, so the events they cause compare equal.
//! - `snapshot`: the extended layout poster mode returns to. It follows the user's changes in poster
//!   mode and is frozen while mirrored.
//! - `original`: the layout from before Perdeon's first change, put back on a clean quit. It exists
//!   only while such a change is in effect: it is dropped when the user rearranges the outputs and
//!   when the layout matches it again.
//! - `set_aside`: `original` while only the modes differ, as during a full-screen game.
//! - `notes`: what the layout alone does not tell about an output. One the user switched off stays
//!   off until they switch it on or plug it in again. One that still waits for its place, or for
//!   the mirror, does so until a reaction succeeded, so neither a failure nor a missing primary makes
//!   Perdeon forget it. Each output has one note at most, and none that contradicts the layout.
//! - `known_primaries`: who the user's main monitor is when the display server does not say.
//!
//! What was requested: `control_mode` and `effective_mode`. A request changes them only after the
//! layout was read back. `late` remembers a request that the display server accepted without showing
//! the result in time, so that result is not taken for a change by the user.
//!
//! What failed: `unfinished` says why the current mode is not completely in effect. `resync` spaces
//! out the attempts to finish it, `backoff` those to start or to change the mode at all. A request, a
//! resume and a layout nobody has tried yet are reasons to try earlier; the events that a failed
//! change causes are not. `mirror_attempts` remembers a mirror that failed in front of the user's
//! eyes: the automation does not repeat it until other displays are there or the user asks.
//!
//! `snapshot`, `original` and `known_primaries` are written to `state.json` before the layout changes,
//! so a crash at any point leaves enough behind for the next start to recover.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use perdeon_native::placement::{DisplaySet, MirrorAttempts, MirrorError};
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use crate::config::{
    AutomationPolicy, Config, PointerPolicy, PosterOutputsSpec, ProtectionMode, RestoreMode,
};
use crate::core::automation::{AutomationEngine, AutomationInputs};
use crate::core::backend::{DisplayBackend, PendingArtworkJob, ScreensDisturbed};
use crate::core::layout::{
    is_currently_mirrored, is_laptop_panel, is_plan_visible, plan_mirror_layout_with_origin,
    plan_poster_layout_with_origin, plan_recorded_layout, resolve_roles_keeping_primary,
    select_restore_mode, LayoutError, MonitorRoles,
};
use crate::core::types::{
    ControlMode, DisplaySnapshot, EffectiveMode, JailBackendKind, LayoutPlan, ModeInfo,
    OriginalLayout, OutputInfo, OutputSnapshot, Rect, RequestedMode, ScreenTopology,
};
use crate::poster::{ArtworkSignature, ComposedPoster};
use crate::state::{load_state, save_state, set_aside_state, PersistedState, StateError};
use crate::triggers::ProcessScanner;

/// How long a display server may take to report a layout it has accepted.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(1);
const SETTLE_POLL: Duration = Duration::from_millis(100);

/// How long after a hotplug or a resume a rearrangement still counts as the desktop's answer to it,
/// and how long the result of a request that timed out is accepted.
const REACTION_WINDOW: Duration = Duration::from_secs(5);

/// Attempts to finish a reaction while the layout stays the same. A display server that refused that
/// often is not going to give in, and every attempt can make the screens flicker.
const MAX_RESYNC_FAILURES: u32 = 6;

/// Marks a mode error as "this session cannot do that", so clients can tell it from a failure.
pub const UNSUPPORTED_PREFIX: &str = "UNSUPPORTED_CAPABILITY: ";

/// `GetStatus` D-Bus / IPC yanıtı ve `perdeon status --json` çıktısı.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusReport {
    pub version: String,
    pub mode: EffectiveMode,
    pub control: String,
    pub auto: bool,
    pub active_triggers: Vec<String>,
    pub external_session: bool,
    pub grace_remaining_ms: Option<u64>,
    #[serde(default)]
    pub pending_mirror_confirmation: bool,
    #[serde(default)]
    pub automation_policy: AutomationPolicy,
    #[serde(default)]
    pub protection_mode: ProtectionMode,
    pub primary: Option<OutputStatus>,
    pub poster_outputs: Vec<OutputStatus>,
    pub missing_poster_outputs: Vec<String>,
    pub poster_windows: Vec<String>,
    pub poster_files: PosterFilesStatus,
    pub jail: JailStatus,
    pub has_snapshot: bool,
    /// Why the mode is not completely in effect: a poster output is not covered although poster mode
    /// is on, or an output is not mirrored although mirror mode is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_problem: Option<crate::video::Problem>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video_ended: bool,
    /// No system primary and a previously closed laptop changed desk during a crash.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputStatus {
    pub name: String,
    pub connected: bool,
    pub is_primary: bool,
    pub geometry: Option<Rect>,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PosterFilesStatus {
    pub background: String,
    pub logo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JailStatus {
    pub configured: bool,
    pub active: bool,
    pub backend: JailBackendKind,
    pub barriers: usize,
    #[serde(default)]
    pub policy: PointerPolicy,
}

/// Why a mode is applied. Only the first two may split outputs the user has mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cause {
    DaemonStart,
    Requested,
    /// Something happened that may need a reaction.
    Refresh,
    /// Like `Refresh`, while the last reaction failed and waits to be repeated: follow the layout,
    /// but do not try to change it.
    Observe,
}

impl Cause {
    fn is_reaction(self) -> bool {
        matches!(self, Self::Refresh | Self::Observe)
    }
}

/// What a layout change has to achieve before it counts as done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutGoal {
    Extended,
    Mirrored,
    Original { mirrored: bool },
}

/// What the layout alone does not tell about a connected output. Without a note it is where it
/// belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Note {
    /// By the user, so it stays off until they switch it on or plug it in again.
    SwitchedOff,
    /// Plugged in while Perdeon was running, and not taken care of yet. It goes to its recorded place.
    PluggedIn,
    /// Off or mirrored when Perdeon started, or apart when it renewed a mirror, and not taken care of
    /// yet.
    Waiting,
}

/// What happened to the layout since it was read back last.
#[derive(Debug, Default)]
struct LayoutDiff {
    changed: bool,
    /// The same outputs are connected, but somebody arranged them differently.
    rearranged: bool,
    /// Outputs the user switched on.
    switched_on: BTreeSet<String>,
    /// The layout that was read back last.
    before: Option<ScreenTopology>,
}

/// The display server accepted a layout, but did not show it in time.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct NotShown(String);

/// A mode request that failed with [`NotShown`], and what goes with it if the layout comes late.
#[derive(Debug)]
struct LateResult {
    mode: EffectiveMode,
    control: ControlMode,
    snapshot: Option<DisplaySnapshot>,
    original: Option<OriginalLayout>,
    until: Instant,
}

#[derive(Debug, Clone)]
struct PosterProblem {
    unsupported: bool,
    reason: String,
}

/// Spaces out automatic attempts after a failed layout change, so a display server that keeps
/// refusing does not make the screens flicker.
#[derive(Debug, Default)]
struct RetryBackoff {
    failures: u32,
    not_before: Option<Instant>,
}

impl RetryBackoff {
    fn is_blocked(&self, now: Instant) -> bool {
        self.not_before.is_some_and(|t| now < t)
    }

    fn failed(&mut self, now: Instant) {
        self.failures += 1;
        let delay = Duration::from_secs((1 << self.failures.min(6)).min(60));
        self.not_before = now.checked_add(delay);
    }

    fn record<T>(&mut self, now: Instant, result: Result<T>) -> Result<T> {
        if result.is_ok() {
            *self = Self::default();
        } else {
            self.failed(now);
        }
        result
    }
}

/// Durum makinesi + ekran/poster/hapis düzenleyici çekirdeği.
pub struct ModeController<B: DisplayBackend> {
    base_config: Config,
    config: Config,
    active_auto_profile: Option<String>,
    backend: B,
    state_path: PathBuf,
    jail_override_disabled: bool,
    nonblocking_artwork: bool,
    playback: crate::video::Playback,
    watchdog: crate::watchdog::Watchdog,
    pending_artwork_jobs: Vec<PendingArtworkJob>,
    control_mode: ControlMode,
    effective_mode: EffectiveMode,
    pending_mirror_confirmation: bool,
    sleeping: bool,
    /// Automation waits for the unlock. Windows refuses layout changes until then.
    locked: bool,
    startup_converged: bool,
    state_loaded: bool,
    snapshot: Option<DisplaySnapshot>,
    original: Option<OriginalLayout>,
    /// `original` while an output runs in another mode, as in a full-screen game, and the layout it
    /// belongs to. Once the outputs are back in that layout, `original` counts again.
    set_aside: Option<(OriginalLayout, ScreenTopology)>,
    /// The layout before an output changed its mode in poster mode, as for a full-screen game. If a
    /// mirror begins meanwhile and the main monitor returns to that mode, this is the layout to go
    /// back to and not the one of the game. A mode the user has chosen stays, so nothing happens.
    before_game: Option<ScreenTopology>,
    notes: BTreeMap<String, Note>,
    /// Primaries by name, for the times when the display server does not mark one or cannot tell it
    /// from a mirror. The first one that is switched on counts, the others stood in for it.
    known_primaries: Vec<String>,
    joined_panel: Option<String>,
    review_primary: bool,
    automation: AutomationEngine,
    last_topology: Option<ScreenTopology>,
    /// The layout the last look started from. A display server that undoes a refused change by
    /// itself gets back to it.
    acted_on: Option<ScreenTopology>,
    last_roles: Option<MonitorRoles>,
    poster_problem: Option<PosterProblem>,
    /// Desktops answer a hotplug or a resume with a layout of their own.
    desktop_busy_until: Option<Instant>,
    late: Option<LateResult>,
    /// A layout the server accepted but had not applied by the read-back timeout.
    pending_plan: Option<(LayoutPlan, Instant)>,
    unfinished: Option<String>,
    resync: RetryBackoff,
    backoff: RetryBackoff,
    mirror_attempts: MirrorAttempts,
}

impl<B: DisplayBackend> ModeController<B> {
    pub fn new(config: Config, backend: B, state_path: PathBuf, no_jail: bool) -> Self {
        let automation = AutomationEngine::new(&config.triggers, config.mirror.grace_ms);
        Self {
            base_config: config.clone(),
            config,
            active_auto_profile: None,
            backend,
            state_path,
            jail_override_disabled: no_jail,
            nonblocking_artwork: false,
            playback: crate::video::Playback::default(),
            watchdog: Default::default(),
            pending_artwork_jobs: Vec::new(),
            control_mode: ControlMode::Auto,
            effective_mode: EffectiveMode::Poster,
            pending_mirror_confirmation: false,
            sleeping: false,
            locked: false,
            startup_converged: false,
            state_loaded: false,
            snapshot: None,
            original: None,
            set_aside: None,
            before_game: None,
            notes: BTreeMap::new(),
            known_primaries: Vec::new(),
            joined_panel: None,
            review_primary: false,
            automation,
            last_topology: None,
            acted_on: None,
            last_roles: None,
            poster_problem: None,
            desktop_busy_until: None,
            late: None,
            pending_plan: None,
            unfinished: None,
            resync: RetryBackoff::default(),
            backoff: RetryBackoff::default(),
            mirror_attempts: MirrorAttempts::default(),
        }
    }

    pub(crate) fn start_watchdog(&mut self) {
        if self.watchdog.start() {
            // A recovery must never resume a presentation on the strength of a still-running trigger.
            self.control_mode = ControlMode::ManualPoster;
            warn!("Daemon stopped unexpectedly. Restoring poster mode until the user resumes automation");
        }
    }

    /// Enables non-blocking artwork scheduling so heavy 4K Lanczos3 work runs off the main loop.
    pub fn set_nonblocking_artwork(&mut self, enabled: bool) {
        self.nonblocking_artwork = enabled;
    }

    /// Drains any pending artwork jobs that the daemon should compose in `spawn_blocking`.
    pub fn take_pending_artwork_jobs(&mut self) -> Vec<PendingArtworkJob> {
        std::mem::take(&mut self.pending_artwork_jobs)
    }

    pub(crate) async fn next_video_frame(&mut self) {
        let frame = self.playback.next().await;
        if self.effective_mode != EffectiveMode::Poster || self.locked || self.sleeping {
            self.playback.stop();
            return;
        }
        match frame {
            Ok(frame) => {
                if let Err(err) = self.backend.apply_composed_poster(frame) {
                    self.playback.stop();
                    self.playback.problem = Some(crate::video::Problem::Playback);
                    warn!(error = %err, "Cannot display video on the curtain");
                }
            }
            Err(problem) => self.playback.problem = Some(problem),
        }
    }

    /// Installs a background-composed poster onto matching active poster windows.
    /// Discards stale renders whose artwork signature no longer matches the active config.
    pub fn apply_composed_poster(&mut self, composed: ComposedPoster) -> Result<()> {
        if self.effective_mode != EffectiveMode::Poster {
            return Ok(());
        }
        let current_sig = ArtworkSignature::capture(&self.config.poster);
        if composed.signature != current_sig {
            return Ok(());
        }
        self.backend.apply_composed_poster(composed)
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn effective_mode(&self) -> EffectiveMode {
        self.effective_mode
    }

    #[cfg(feature = "gui")]
    pub(crate) fn can_announce_updates(&self) -> bool {
        !self.locked
            && !self.sleeping
            && self.effective_mode == EffectiveMode::Poster
            && !self
                .automation
                .snapshot(Instant::now(), self.effective_mode)
                .external_session
    }

    /// The mode that menus mark as chosen. Automatic switching with nothing to watch for is just
    /// the poster, and the window says so too.
    pub fn chosen_mode(&self) -> ControlMode {
        if self.control_mode != ControlMode::Auto || self.config().shares_by_itself() {
            self.control_mode
        } else if self.effective_mode() == EffectiveMode::Mirror {
            ControlMode::ManualMirror
        } else {
            ControlMode::ManualPoster
        }
    }

    pub fn control_mode(&self) -> ControlMode {
        self.control_mode
    }

    pub fn effective_pointer_policy(&self) -> PointerPolicy {
        if self.jail_override_disabled {
            PointerPolicy::Disabled
        } else {
            self.config.general.effective_pointer_policy()
        }
    }

    pub fn jail_enabled(&self) -> bool {
        self.effective_pointer_policy() != PointerPolicy::Disabled
    }

    /// Retries `startup()` on housekeeping ticks if the initial boot-time startup attempt failed
    /// (e.g., transient display server initialization race or disconnected monitor), and repeats a
    /// reaction to a layout change that failed.
    /// Returns `Ok(true)` when something was retried successfully, `Ok(false)` if nothing is pending.
    pub fn retry_startup_if_needed<S: ProcessScanner>(
        &mut self,
        scanner: &mut S,
        now: Instant,
    ) -> Result<bool> {
        if !self.startup_converged {
            if self.backoff.is_blocked(now) {
                return Ok(false);
            }
            let result = self.startup(scanner, now).map(|_| true);
            return self.backoff.record(now, result);
        }
        if self.unfinished.is_none()
            || self.resync.failures >= MAX_RESYNC_FAILURES
            || self.resync.is_blocked(now)
        {
            return Ok(false);
        }
        self.react(now, Cause::Refresh)?;
        Ok(true)
    }

    /// Whether `topology` is neither what the last attempt left behind nor what it started from.
    /// Failed changes cause events as well, and those must not be the reason for the next attempt.
    fn is_news(&self, topology: &ScreenTopology) -> bool {
        [&self.last_topology, &self.acted_on]
            .into_iter()
            .flatten()
            .all(|seen| !same_arrangement(seen, topology))
    }

    /// Brings the current mode in line with the layout as it is now.
    fn react(&mut self, now: Instant, cause: Cause) -> Result<()> {
        let result = match self.effective_mode {
            EffectiveMode::Poster => self.apply_poster(false, cause),
            EffectiveMode::Mirror => self.apply_mirror(cause),
        };
        if let Err(err) = &result {
            self.unfinished = Some(err.to_string());
        }
        if self.unfinished.is_some() && cause == Cause::Refresh {
            self.resync.failed(now);
        }
        self.persist_state(); // what the user has changed counts, even if the reaction failed
        result.map(|_| ())
    }

    fn apply_auto_profile_decision(&mut self, profile_name: Option<String>) -> bool {
        if profile_name == self.active_auto_profile {
            return false;
        }
        match profile_name {
            Some(name) => {
                if let Ok(applied) = self.base_config.with_profile_applied(&name) {
                    self.config = applied;
                    self.active_auto_profile = Some(name);
                    true
                } else {
                    false
                }
            }
            None => {
                self.config = self.base_config.clone();
                self.active_auto_profile = None;
                true
            }
        }
    }

    /// Daemon start: recovers from a crash in mirror mode, then applies poster mode. Live triggers
    /// are evaluated afterwards.
    pub fn startup<S: ProcessScanner>(&mut self, scanner: &mut S, now: Instant) -> Result<bool> {
        let topology = self.backend.query_topology()?;
        self.load_saved_state(&topology);
        // Anything else that enters mirror mode also ends the start phase.
        let recovered_from_crash = self.effective_mode == EffectiveMode::Mirror;

        // Once this succeeded, the regular trigger evaluation takes care of anything that fails.
        let initial_changed = match self.apply_poster(false, Cause::DaemonStart) {
            Ok(changed) => changed,
            Err(err) => {
                // Repeating the start cannot bring a missing primary. When it is plugged in, that is
                // a layout change like any other.
                self.startup_converged |=
                    is_primary_missing(&err) && self.effective_mode == EffectiveMode::Poster;
                return Err(err);
            }
        };
        if self.unfinished.is_some() {
            self.resync.failed(now);
        }

        if !recovered_from_crash {
            let watched = self.automation.all_watched_processes();
            let matched = scanner.running_matches(&watched);
            let inputs = AutomationInputs {
                running_processes: matched,
                local_minutes_of_day: perdeon_native::local_minutes_of_day(),
                ..Default::default()
            };
            let decision =
                self.automation
                    .evaluate(self.control_mode, self.effective_mode, &inputs, now);
            let profile_changed = self.apply_auto_profile_decision(decision.apply_profile);
            self.pending_mirror_confirmation = decision.pending_confirmation;

            if self.control_mode == ControlMode::Auto
                && decision.target_mode == EffectiveMode::Mirror
            {
                let mirror_changed = self.apply_mirror(Cause::Requested)?;
                self.persist_state();
                return Ok(initial_changed || mirror_changed);
            } else if profile_changed && self.effective_mode == EffectiveMode::Poster {
                let _ = self.apply_poster(true, Cause::Refresh);
            }
        }

        self.persist_state();
        Ok(initial_changed)
    }

    /// Takes over what the previous run left in `state.json`. A clean quit leaves nothing.
    fn load_saved_state(&mut self, topology: &ScreenTopology) {
        if std::mem::replace(&mut self.state_loaded, true) {
            return;
        }
        let saved = match load_state(&self.state_path) {
            Ok(Some(saved)) => saved,
            Ok(None) => return,
            Err(err) => {
                let kept = match err {
                    StateError::Parse { .. } | StateError::UnsupportedVersion { .. } => {
                        set_aside_state(&self.state_path)
                    }
                    _ => None,
                };
                warn!(error = %err, ?kept, "Önceki state.json okunamadı; temiz başlatılıyor");
                return;
            }
        };
        // Nothing to extend was known when the mirror began, so there is only the original layout.
        // If that shows a mirror of the user, there is no snapshot at all.
        let original = saved.original.as_ref();
        let before_change = original.filter(|o| !o.mirrored).map(|o| &o.layout);
        let snapshot = saved.snapshot.or_else(|| before_change.cloned());
        if snapshot.is_none() && original.is_none() {
            return;
        }
        // A service manager may beat the watchdog to the lock. A clean shutdown
        // clears both layouts, so a surviving one must not auto-share either.
        if self.watchdog.active() {
            self.control_mode = ControlMode::ManualPoster;
        }
        self.backend.recall_scales(&saved.scales);
        let recorded = || snapshot.iter().flat_map(|s| &s.outputs);
        self.known_primaries = saved.known_primaries;
        self.joined_panel = saved
            .joined_panel
            .filter(|name| is_laptop_panel(name) && topology.active_geometry(name).is_some());
        if self.known_primaries.is_empty() {
            let primary = recorded().find(|o| o.is_primary); // all that older versions have saved
            self.known_primaries.extend(primary.map(|o| o.name.clone()));
        }

        if saved.effective_mode == EffectiveMode::Mirror {
            // Output names are no help here: Windows renames a cloned output, others hide it.
            let before = before_change.or(snapshot.as_ref());
            let is_off = |o: &OutputSnapshot| topology.active_geometry(&o.name).is_none();
            // A clone can leave the primary flag on a disconnected output. The remaining
            // screen is still in the clone's mode, even though no rectangles now overlap.
            let lost_primary = topology
                .outputs
                .iter()
                .any(|o| !o.connected && o.is_primary)
                && before.is_some_and(|b| b.outputs.iter().any(|o| o.is_primary && !is_off(o)));
            let still_mirrored = topology.has_overlapping_outputs()
                || lost_primary
                || before.is_some_and(|before| before.outputs.iter().any(is_off));
            if !still_mirrored {
                info!("Previous run ended in mirror mode, but the outputs are extended again; keeping that layout");
                // A primary that was off and has left the desk may return.
                // Remember only the flag and keep the layout the desktop chose.
                if let Some(name) = original
                    .and_then(|o| o.unplaced_primary.as_ref())
                    .filter(|name| !topology.find_output(name).is_some_and(|o| o.connected))
                {
                    let mut current = OriginalLayout::capture(topology);
                    current.unplaced_primary = Some(name.clone());
                    current
                        .layout
                        .outputs
                        .iter_mut()
                        .for_each(|o| o.is_primary = false);
                    self.original = Some(current);
                }
                return;
            }
            warn!(
                path = %self.state_path.display(),
                "Önceki oturum ayna modunda beklenmedik şekilde sonlanmış; ekran snapshot'a geri alınıyor"
            );
            self.original = saved.original.or_else(|| {
                let mut layout = snapshot.clone()?;
                // The snapshot also names a primary if the display server marks none.
                if !topology.outputs.iter().any(|o| o.is_primary) {
                    layout.outputs.iter_mut().for_each(|o| o.is_primary = false);
                }
                Some(OriginalLayout {
                    layout,
                    switched_off: Vec::new(),
                    mirrored: false,
                    unplaced_primary: None,
                })
            });
            self.effective_mode = EffectiveMode::Mirror;
        } else {
            let untouched = recorded().all(|o| {
                topology
                    .find_output(&o.name)
                    .filter(|now| now.connected && now.geometry.is_some())
                    .map_or(true, |now| o.describes(now))
            });
            // A laptop that was docked with a closed lid has another main monitor on another desk: its
            // panel, and not the projector that is on the same connector now.
            let was_off = |name: &String| {
                let original = saved.original.as_ref();
                original.is_some_and(|o| o.switched_off.contains(name))
            };
            // A change of panel resolution at the same origin leaves the same desk in use.
            // Moving both outputs can mean a projector uses the old monitor's connector.
            let same_desk = recorded().any(|o| {
                o.is_primary
                    && !is_laptop_panel(&o.name)
                    && topology
                        .find_output(&o.name)
                        .is_some_and(|now| now.connected && o.describes(now))
            });
            // The lid may have opened just before a crash, with no chance to process
            // the layout event. Coordinates can then change for both outputs at once.
            let same_monitor = saved.dock_monitor.as_ref().and_then(|(name, id)| {
                if !recorded().any(|o| o.is_primary && o.name == *name)
                    || topology.active_geometry(name).is_none()
                {
                    return None;
                }
                self.backend.monitor_identity(name).map(|now| &now == id)
            });
            let untouched = untouched && same_monitor != Some(false);
            let same_desk = same_desk && same_monitor != Some(false);
            let took_part = |now: &OutputInfo| {
                recorded().any(|o| o.name == now.name)
                    && (untouched
                        || !was_off(&now.name)
                        || same_monitor == Some(true)
                        || (same_desk
                            && recorded().any(|o| {
                                o.name == now.name
                                    && now.geometry.is_some_and(|r| (r.x, r.y) == (o.x, o.y))
                            }))
                        || self.joined_panel.as_ref() == Some(&now.name))
            };
            let mut panels = topology.outputs.iter().filter(|o| is_laptop_panel(&o.name));
            if panels.any(|panel| panel.geometry.is_some() && !took_part(panel)) {
                // A connector name alone cannot tell a desk monitor from a projector.
                // Prefer covering the external screen and surface the ambiguity.
                self.review_primary = !self.has_real_primary(topology)
                    && self.known_primaries.iter().any(|name| {
                        !is_laptop_panel(name) && topology.active_geometry(name).is_some()
                    });
                self.known_primaries.clear();
            }
            if untouched {
                self.original = saved.original;
            }
            // If it is off now, it is a panel behind a closed lid and another one takes over.
            let is_off = |name: &String| {
                let now = topology.find_output(name).filter(|o| o.connected);
                now.is_some_and(|o| o.geometry.is_none())
            };
            self.known_primaries.retain(|name| !is_off(name));
        }
        self.snapshot = snapshot;
    }

    /// Approves a pending mirror confirmation under `AutomationPolicy::Confirm` while preserving
    /// `ControlMode::Auto`, so Perdeon automatically returns to Poster once the trigger ends.
    pub fn confirm_mirror(&mut self) -> Result<bool> {
        if self.control_mode != ControlMode::Auto || !self.pending_mirror_confirmation {
            bail!("No pending mirror confirmation to approve");
        }
        if !self.automation.confirm_mirror() {
            bail!("No active trigger awaiting mirror confirmation");
        }
        let prev = self.effective_mode;
        self.mirror_attempts.forget();
        match self.apply_mirror(Cause::Requested) {
            Ok(_) => {
                self.pending_mirror_confirmation = false;
                self.persist_state();
                Ok(self.effective_mode != prev)
            }
            Err(err) => Err(err),
        }
    }

    /// Kullanıcı/D-Bus/CLI/IPC üzerinden gelen mod isteğini uygular.
    /// Etkin mod değiştiyse `Ok(true)` döner.
    pub fn set_mode(&mut self, requested: RequestedMode) -> Result<bool> {
        let prev_effective = self.effective_mode;
        let prev_control = self.control_mode;
        let prev_pending = self.pending_mirror_confirmation;
        self.mirror_attempts.forget();

        let apply_result: Result<bool> = match requested {
            RequestedMode::Auto => {
                self.control_mode = ControlMode::Auto;
                self.automation.reset_grace_for_auto();
                if self.automation.has_live_trigger() {
                    match self.config.triggers.policy {
                        AutomationPolicy::Auto => {
                            self.pending_mirror_confirmation = false;
                            self.apply_mirror(Cause::Requested)
                        }
                        AutomationPolicy::Confirm => {
                            self.pending_mirror_confirmation = true;
                            self.apply_poster(false, Cause::Requested)
                        }
                        AutomationPolicy::Disabled => {
                            self.pending_mirror_confirmation = false;
                            self.apply_poster(false, Cause::Requested)
                        }
                    }
                } else {
                    self.pending_mirror_confirmation = false;
                    self.apply_poster(false, Cause::Requested)
                }
            }
            RequestedMode::Poster => {
                self.control_mode = ControlMode::ManualPoster;
                self.pending_mirror_confirmation = false;
                self.apply_poster(false, Cause::Requested)
            }
            RequestedMode::Mirror => {
                self.control_mode = ControlMode::ManualMirror;
                self.pending_mirror_confirmation = false;
                self.apply_mirror(Cause::Requested)
            }
        };

        if let Err(err) = apply_result {
            // The mode can have changed all the same, if only the curtain has nowhere to go.
            if self.effective_mode == prev_effective {
                self.control_mode = prev_control;
                self.pending_mirror_confirmation = prev_pending;
            }
            return Err(err);
        }

        self.persist_state();
        Ok(self.effective_mode != prev_effective)
    }

    /// What to answer a client that asked for poster mode. The mode itself is set, but success is
    /// only reported if there is something to show for it.
    pub fn poster_request_result(&self) -> std::result::Result<(), String> {
        if self.effective_mode != EffectiveMode::Poster || self.curtain_is_complete() {
            return Ok(());
        }
        match (&self.poster_problem, &self.unfinished) {
            (Some(problem), _) if problem.unsupported => {
                Err(format!("{UNSUPPORTED_PREFIX}{}", problem.reason))
            }
            (Some(PosterProblem { reason, .. }), _) | (None, Some(reason)) => Err(reason.clone()),
            (None, None) => match &self.last_roles {
                Some(roles) if roles.main_area().is_none() && !roles.poster_rects().is_empty() => {
                    Err(format!(
                        "{}, the main monitor, is off, so no poster is shown; \
                         switch it on or change general.primary",
                        roles.primary.name
                    ))
                }
                _ => Ok(()),
            },
        }
    }

    /// Whether there are poster outputs and a poster covers every one of them.
    fn curtain_is_complete(&self) -> bool {
        let covered = self.backend.poster_window_outputs();
        let targets = self.last_roles.as_ref().map(MonitorRoles::poster_targets);
        targets.is_some_and(|t| !t.is_empty() && t.iter().all(|(name, _)| covered.contains(name)))
    }

    /// `poster <-> mirror` geçişi yapar ve `auto` modunu bırakıp manuele geçer (F6).
    pub fn toggle(&mut self) -> Result<bool> {
        let next = match self.effective_mode {
            EffectiveMode::Poster => RequestedMode::Mirror,
            EffectiveMode::Mirror => RequestedMode::Poster,
        };
        self.set_mode(next)
    }

    /// Harici oturum başlatıldı (D-Bus `SessionStarted` / CLI `session start`).
    pub fn session_started(&mut self, now: Instant) -> Result<bool> {
        self.automation.session_started(now);
        if self.control_mode == ControlMode::Auto && self.effective_mode != EffectiveMode::Mirror {
            match self.config.triggers.policy {
                AutomationPolicy::Auto => {
                    self.pending_mirror_confirmation = false;
                    self.apply_mirror(Cause::Requested)?;
                    self.persist_state();
                    return Ok(true);
                }
                AutomationPolicy::Confirm => {
                    self.pending_mirror_confirmation = true;
                }
                AutomationPolicy::Disabled => {}
            }
        }
        Ok(false)
    }

    /// Harici oturum sonlandı (D-Bus `SessionEnded` / CLI `session end`).
    pub fn session_ended(&mut self, now: Instant) -> Result<bool> {
        self.automation.session_ended(now);
        let snap = self.automation.snapshot(now, self.effective_mode);
        let should_hold = snap.external_session
            || !snap.active_triggers.is_empty()
            || snap.grace_remaining_ms.is_some();
        if !should_hold {
            self.pending_mirror_confirmation = false;
        }
        if self.control_mode == ControlMode::Auto
            && !should_hold
            && self.effective_mode != EffectiveMode::Poster
        {
            self.apply_poster(false, Cause::Requested)?;
            self.persist_state();
            return Ok(true);
        }
        Ok(false)
    }

    /// Süreç taraması, zamanlama kuralları ve `grace_ms`/oturum zaman aşımı değerlendirme turu.
    /// Etkin mod değiştiyse `Ok(true)` döner.
    pub fn poll_triggers<S: ProcessScanner>(
        &mut self,
        scanner: &mut S,
        now: Instant,
    ) -> Result<bool> {
        self.watchdog.check();
        if self.sleeping || self.locked {
            return Ok(false);
        }

        let watched = self.automation.all_watched_processes();
        let matched = scanner.running_matches(&watched);
        let inputs = AutomationInputs {
            running_processes: matched,
            local_minutes_of_day: perdeon_native::local_minutes_of_day(),
            ..Default::default()
        };
        let decision =
            self.automation
                .evaluate(self.control_mode, self.effective_mode, &inputs, now);

        if decision.session_timed_out {
            warn!("Harici oturum zaman aşımına uğradı; otomatik tetikleme sıfırlandı");
        }

        self.pending_mirror_confirmation = decision.pending_confirmation;

        if decision.overridden_by_manual {
            return Ok(false);
        }

        let profile_changed = self.apply_auto_profile_decision(decision.apply_profile);

        if decision.target_mode == self.effective_mode {
            if profile_changed && self.effective_mode == EffectiveMode::Poster {
                self.apply_poster(true, Cause::Refresh)?;
                self.persist_state();
            }
            if self.startup_converged {
                self.backoff = RetryBackoff::default();
            }
            return Ok(false);
        }
        if self.backoff.is_blocked(now) {
            return Ok(false);
        }

        let applied = match decision.target_mode {
            EffectiveMode::Mirror => {
                info!(
                    triggers = ?decision.active_triggers,
                    external_session = decision.external_session,
                    matched_rule = ?decision.matched_rule,
                    "Tetikleyici etkinleşti; ayna moduna geçiliyor"
                );
                self.apply_mirror(Cause::Requested)
            }
            EffectiveMode::Poster => {
                info!("Tetikleyiciler sonlandı; poster moduna dönülüyor");
                self.apply_poster(profile_changed, Cause::Requested)
            }
        };
        self.backoff.record(now, applied)?;
        self.persist_state();
        Ok(true)
    }

    /// Sistem uykuya geçerken (`PrepareForSleep(true)`): `poster_on_sleep = true` ise
    /// ekranı poster moduna çekip snapshot'ı kaydeder.
    pub fn on_prepare_for_sleep(&mut self) -> Result<bool> {
        self.playback.stop();
        self.sleeping = true;
        if !self.config.general.poster_on_sleep {
            return Ok(false);
        }
        let prev = self.effective_mode;
        if self.control_mode == ControlMode::ManualMirror {
            self.control_mode = ControlMode::Auto;
        }
        self.apply_poster(false, Cause::Refresh)?;
        self.persist_state();
        Ok(self.effective_mode != prev)
    }

    /// Sistem uykudan uyandığında veya ekran kilidi açıldığında çağrılır.
    /// Verifies the current mode and never changes it. If the switch to poster before the sleep
    /// failed, `on_prepare_for_sleep` left automatic control behind, which makes up for it.
    pub fn on_wake_resume(&mut self, force_rearm_jail: bool) -> Result<bool> {
        if std::mem::take(&mut self.sleeping) {
            self.expect_desktop_reaction();
        }
        let prev = self.effective_mode;
        self.react(self.backend.now(), Cause::Refresh)?;
        if force_rearm_jail && self.effective_mode == EffectiveMode::Poster {
            if let (Some(topology), Some(roles)) =
                (self.last_topology.clone(), self.last_roles.clone())
            {
                self.confine_pointer(&topology, &roles, true);
            }
        }
        Ok(self.effective_mode != prev)
    }

    /// Locking the screen does not change the mode; `poster_on_sleep` is about sleep only.
    pub fn on_screen_locked(&mut self) {
        self.playback.stop();
        self.locked = true;
    }

    pub fn on_screen_unlocked(&mut self) -> Result<bool> {
        self.locked = false;
        self.on_wake_resume(true)
    }

    /// Call this as soon as the system is awake again, before anything else. Desktops put the outputs
    /// back in order then, and that is not a decision of the user.
    pub fn on_resumed(&mut self) {
        self.expect_desktop_reaction();
    }

    fn expect_desktop_reaction(&mut self) {
        self.desktop_busy_until = self.backend.now().checked_add(REACTION_WINDOW);
    }

    fn desktop_is_busy(&self) -> bool {
        self.sleeping
            || self
                .desktop_busy_until
                .is_some_and(|until| self.backend.now() < until)
    }

    /// Reacts to a layout change reported by the display server, whoever caused it.
    pub fn on_topology_changed(&mut self) -> Result<()> {
        if self.state_loaded && !self.startup_converged {
            // A different layout is a new chance for the start that failed; do not wait it out.
            let topology = self.backend.query_topology()?;
            if self.is_news(&topology) {
                self.backoff = RetryBackoff::default();
            }
            return Ok(());
        }
        // Until the timer repeats a reaction that failed, events are only followed.
        let mut cause = Cause::Refresh;
        if self.unfinished.is_some() {
            match self.backend.query_topology() {
                Ok(topology) if !self.is_news(&topology) => cause = Cause::Observe,
                // A layout that cannot be read may be a new one. The timer looks again.
                _ => self.resync = RetryBackoff::default(),
            }
        }
        self.react(self.backend.now(), cause)
    }

    /// Reacts to a notification that does not say whose change it reports, or to a periodic look.
    /// Perdeon reads its own changes back before it returns, so only a layout that differs from
    /// that is news. Returns whether it was.
    pub fn notice_layout_change(&mut self) -> Result<bool> {
        let now = self.backend.query_topology()?;
        if self.last_topology.as_ref() == Some(&now) {
            return Ok(false);
        }
        self.on_topology_changed().map(|()| true)
    }

    /// Poster dosyalarının mtime değişikliğini kontrol eder ve değiştiyse yeniden çizer.
    pub fn check_artwork_reload(&mut self, force: bool) -> Result<()> {
        if self.effective_mode != EffectiveMode::Poster {
            return Ok(());
        }
        let Some(roles) = &self.last_roles else {
            return Ok(());
        };
        let targets = roles.poster_targets();
        if targets.is_empty() {
            return Ok(());
        }
        let result = self.sync_poster_targets(&targets, force);
        if self.poster_problem.as_ref().is_some_and(|p| p.unsupported) {
            return Ok(()); // already reported, and nothing changes until the session does
        }
        result
    }

    /// SIGHUP veya `Reload` çağrısıyla yeni yapılandırmayı canlı uygular.
    /// The new config is in effect in any case. Returns why the screens do not follow it yet, if they
    /// do not; that is tried again like any reaction that failed.
    #[must_use]
    pub fn reload_config(&mut self, new_config: Config) -> Option<String> {
        self.playback.on_reload(&new_config.poster);
        self.automation
            .update_config(&new_config.triggers, new_config.mirror.grace_ms);
        self.base_config = new_config.clone();
        self.config = new_config;
        self.active_auto_profile = None;
        self.resync = RetryBackoff::default();
        let result = match self.effective_mode {
            EffectiveMode::Poster => self.apply_poster(true, Cause::Refresh),
            EffectiveMode::Mirror => self.apply_mirror(Cause::Requested),
        };
        let problem = result.err().map(|err| err.to_string());
        if problem.is_some() {
            if self.effective_mode == EffectiveMode::Mirror {
                // The new config may want outputs in the mirror that are not in it yet.
                let origin = |area: Rect| (area.x, area.y);
                let main = self.last_roles.as_ref().and_then(|r| r.primary.geometry);
                let outputs = self.last_topology.iter().flat_map(|t| &t.outputs);
                let is_apart = |o: &&OutputInfo| o.geometry.map(origin) != main.map(origin);
                for apart in outputs.filter(|o| o.connected).filter(is_apart) {
                    let note = self.notes.entry(apart.name.clone());
                    note.or_insert(Note::Waiting);
                }
            }
            self.unfinished.clone_from(&problem);
        }
        self.persist_state();
        problem
    }

    /// Clean quit: removes the curtain and the pointer confinement and puts the original layout back.
    /// Afterwards `state.json` holds nothing that could influence the next start. Only if the layout
    /// could not be put back, the recovery data stays there for the next run.
    /// Returns whether the layout is the original one again.
    pub fn shutdown(&mut self) -> bool {
        self.watchdog.stop();
        self.drop_curtain();
        let restored = self.restore_original();
        if let Err(err) = &restored {
            error!(reason = %err, "Kapanışta ekran geri yükleme başarısız");
        } else {
            // The backend must not undo a mirror that the user had before Perdeon.
            self.backend.on_external_layout_change();
        }
        self.backend.shutdown();
        if restored.is_ok() {
            self.effective_mode = EffectiveMode::Poster;
            self.snapshot = None;
            self.original = None;
        }
        self.persist_state();
        restored.is_ok()
    }

    /// Anlık durum raporu üretir (D-Bus / IPC `GetStatus` ve `perdeon status` için).
    pub fn status(&self, now: Instant) -> StatusReport {
        let trig = self.automation.snapshot(now, self.effective_mode);
        let (jail_active, jail_backend, jail_barriers) = self.backend.jail_status();

        let (primary, poster_outputs, missing_poster_outputs) = match &self.last_roles {
            Some(roles) => (
                Some(OutputStatus::from_info(&roles.primary)),
                roles
                    .poster_outputs
                    .iter()
                    .map(OutputStatus::from_info)
                    .collect(),
                roles.missing_configured_posters.clone(),
            ),
            None => (None, Vec::new(), Vec::new()),
        };

        StatusReport {
            version: env!("CARGO_PKG_VERSION").to_string(),
            mode: self.effective_mode,
            control: self.control_mode.label().to_string(),
            auto: self.control_mode.is_auto(),
            active_triggers: trig.active_triggers,
            external_session: trig.external_session,
            grace_remaining_ms: trig.grace_remaining_ms,
            pending_mirror_confirmation: self.pending_mirror_confirmation
                || trig.pending_confirmation,
            automation_policy: self.config.triggers.policy,
            protection_mode: self.config.poster.protection_mode,
            primary,
            poster_outputs,
            missing_poster_outputs,
            poster_windows: self.backend.poster_window_outputs(),
            video_problem: self.playback.problem,
            video_ended: self.playback.ended(),
            review_primary: self.review_primary,
            poster_files: PosterFilesStatus {
                background: self
                    .config
                    .poster
                    .background_path()
                    .map(|p| p.display().to_string())
                    .or_else(|| self.config.poster.preset().map(|p| p.id().to_owned()))
                    .unwrap_or_default(),
                logo: self
                    .config
                    .poster
                    .logo_path()
                    .map(|p| p.display().to_string()),
            },
            jail: JailStatus {
                configured: self.jail_enabled(),
                active: jail_active,
                backend: jail_backend,
                barriers: jail_barriers,
                policy: self.effective_pointer_policy(),
            },
            has_snapshot: self.snapshot.is_some(),
            poster_error: self
                .poster_problem
                .as_ref()
                .filter(|_| self.effective_mode == EffectiveMode::Poster)
                .map(|p| &p.reason)
                .or(self.unfinished.as_ref())
                .cloned(),
        }
    }

    fn sync_poster_targets(
        &mut self,
        targets: &[(String, Rect)],
        force_redraw: bool,
    ) -> Result<()> {
        if !self.config.poster.is_video() || self.locked || self.sleeping {
            self.playback.stop();
        }
        if let Some(reason) = self.backend.poster_surface_unavailable() {
            self.playback.stop();
            self.poster_problem = Some(PosterProblem {
                unsupported: true,
                reason: reason.clone(),
            });
            bail!(reason);
        }
        let result = self.draw_poster_targets(targets, force_redraw);
        if !targets.is_empty() {
            let covers = if self.config.poster.is_strict() {
                self.backend.backup_windows()
            } else {
                Vec::new()
            };
            self.watchdog.protect(covers);
        }
        if result.is_err() {
            self.playback.stop();
        }
        self.poster_problem = result.as_ref().err().map(|err| PosterProblem {
            unsupported: false,
            reason: err.to_string(),
        });
        result
    }

    fn draw_poster_targets(
        &mut self,
        targets: &[(String, Rect)],
        force_redraw: bool,
    ) -> Result<()> {
        if self.nonblocking_artwork {
            let jobs = self.backend.sync_poster_windows_nonblocking(
                targets,
                &self.config.poster,
                force_redraw,
            )?;
            if self.config.poster.is_video() {
                if self.locked || self.sleeping {
                    return Ok(());
                }
                if self.backend.supports_video_frames() {
                    self.playback
                        .sync(&self.config.poster, targets, force_redraw);
                    return Ok(());
                }
                self.playback.stop();
                self.playback.problem = Some(crate::video::Problem::StillOnly);
            }
            for job in jobs {
                if !self.pending_artwork_jobs.iter().any(|j| {
                    j.width == job.width && j.height == job.height && j.signature == job.signature
                }) {
                    self.pending_artwork_jobs.push(job);
                }
            }
            Ok(())
        } else {
            self.backend
                .sync_poster_windows(targets, &self.config.poster, force_redraw)
        }
    }

    /// Compares the layout with the one read back last and remembers it.
    fn observe(&mut self, topology: &ScreenTopology) -> LayoutDiff {
        let mut diff = LayoutDiff::default();
        let compare_primary = !self.backend.primary_is_guessed();
        let before = self.last_topology.take();
        let connected_before = |name: &str| {
            before
                .as_ref()
                .and_then(|t| t.find_output(name))
                .filter(|o| o.connected)
        };

        let mut same_outputs = before.is_some();
        let mut moved: Vec<Rect> = Vec::new();
        // The desktop may still be busy with an output that was just plugged in.
        let busy = self.desktop_is_busy();
        let mut on_by_others: BTreeSet<&str> = BTreeSet::new();
        for now in topology.outputs.iter().filter(|o| o.connected) {
            let Some(old) = connected_before(&now.name) else {
                same_outputs = false;
                if before.is_some() {
                    if is_laptop_panel(&now.name) {
                        self.joined_panel = Some(now.name.clone());
                    }
                    if now.geometry.is_some() {
                        on_by_others.insert(&now.name);
                    }
                    self.notes.insert(now.name.clone(), Note::PluggedIn);
                } else if !stands_alone(topology, now) {
                    self.notes.insert(now.name.clone(), Note::Waiting);
                }
                continue;
            };
            if same_place(old, now) && (!compare_primary || old.is_primary == now.is_primary) {
                continue;
            }
            diff.changed = true;
            match (old.geometry, now.geometry) {
                (None, None) => continue,
                (Some(_), None) => {
                    if self.joined_panel.as_ref() == Some(&now.name) {
                        self.joined_panel = None;
                    }
                    self.notes.insert(now.name.clone(), Note::SwitchedOff);
                }
                (None, Some(_)) if busy && self.is_new(&now.name) => continue,
                (None, Some(_)) => {
                    self.notes.remove(&now.name);
                    on_by_others.insert(&now.name);
                    diff.switched_on.insert(now.name.clone());
                }
                (Some(_), Some(area)) if !same_place(old, now) => moved.push(area),
                _ => {}
            }
            diff.rearranged = true;
        }
        if let Some(before) = &before {
            for gone in before.outputs.iter().filter(|o| o.connected) {
                if !topology
                    .find_output(&gone.name)
                    .is_some_and(|o| o.connected)
                {
                    same_outputs = false;
                    self.notes.remove(&gone.name);
                    if self.joined_panel.as_ref() == Some(&gone.name) {
                        self.joined_panel = None;
                    }
                }
            }
        }
        // When a monitor is plugged in or out, desktops move the others on their own. That is not
        // the user giving up the previous arrangement.
        diff.changed |= !same_outputs;
        diff.rearranged &= same_outputs;
        // A short-lived monitor at the left/top can disappear between two polls.
        // A translation of the entire desktop doesn't claim outputs we turned on.
        if diff.rearranged && before.as_ref().is_some_and(|t| translated(t, topology)) {
            diff.rearranged = false;
        }
        if let Some((plan, until)) = &self.pending_plan {
            if same_outputs && self.backend.now() < *until && is_plan_visible(topology, plan) {
                // A late reply can change the primary flag on another output too.
                diff.rearranged = false;
                for output in &plan.outputs {
                    on_by_others.remove(output.name.as_str());
                }
                self.pending_plan = None;
            } else if !same_outputs || self.backend.now() >= *until {
                self.pending_plan = None;
            }
        }
        // An output that is on was not switched off, whoever switched it on and whenever. Outputs the
        // user has arranged, alone or as a mirror, are where they belong.
        self.notes.retain(|name, note| {
            let area = topology.active_geometry(name);
            match note {
                Note::SwitchedOff => area.is_none(),
                Note::PluggedIn | Note::Waiting => {
                    if diff.rearranged
                        && !busy
                        && area.is_none()
                        && self.effective_mode == EffectiveMode::Poster
                        && *name == self.config.general.primary
                    {
                        // The user arranged the other outputs while the named
                        // primary remained off. Retire its old placement.
                        return false;
                    }
                    let arranged = |area: Rect| moved.iter().any(|m| m.overlaps(area));
                    !(diff.rearranged && area.is_some_and(arranged))
                }
            }
        });
        let set_aside = self.set_aside.iter_mut().map(|(original, _)| original);
        for original in self.original.iter_mut().chain(set_aside) {
            let stays_off = |name: &String| !on_by_others.contains(name.as_str());
            original.switched_off.retain(stays_off);
        }
        if !same_outputs && before.is_some() {
            // Old coordinates cannot be transplanted into an arrangement that gained
            // another display, e.g. one plugged in to the left during a full-screen game.
            if self.effective_mode == EffectiveMode::Poster {
                self.before_game = None;
            }
            self.expect_desktop_reaction();
        }
        self.mirror_attempts
            .displays_changed(&display_set(topology), self.backend.now());
        self.last_topology = Some(topology.clone());
        self.acted_on = Some(topology.clone());
        diff.before = before;
        self.review_original(topology, &diff);
        diff
    }

    /// Whether the output came or was found and still waits to be taken care of.
    fn is_new(&self, name: &str) -> bool {
        matches!(self.notes.get(name), Some(Note::PluggedIn | Note::Waiting))
    }

    fn is_switched_off(&self, name: &str) -> bool {
        self.notes.get(name) == Some(&Note::SwitchedOff)
    }

    /// Whether the original layout still is what the user wants back. In poster mode their own
    /// arrangement replaces it; what they do to a running mirror does not.
    fn review_original(&mut self, topology: &ScreenTopology, diff: &LayoutDiff) {
        if self.effective_mode == EffectiveMode::Poster && diff.rearranged {
            let late = self.late.as_ref();
            let late_mirror = late
                .is_some_and(|l| l.mode == EffectiveMode::Mirror && self.backend.now() < l.until);
            if late_mirror && topology.has_overlapping_outputs() {
                return; // Perdeon asked for this
            }
            match &diff.before {
                Some(before) if only_modes_differ(before, topology) => {
                    if let Some(original) = self.original.take() {
                        self.set_aside = Some((original, before.clone()));
                    }
                    if self.main_mode(before) != self.main_mode(topology) {
                        self.before_game.get_or_insert_with(|| before.clone());
                    }
                }
                _ => self.forget_original(),
            }
        }
        let is_back = |(_, layout): &mut (_, ScreenTopology)| same_arrangement(layout, topology);
        if let Some((original, _)) = self.set_aside.take_if(is_back) {
            self.original = Some(original);
        }
        if self.effective_mode == EffectiveMode::Mirror {
            self.follow_end_of_game(topology);
        } else {
            let main_is_back = self.before_game.as_ref().is_some_and(|before| {
                self.main_mode(before).is_some()
                    && self.main_mode(before) == self.main_mode(topology)
            });
            if main_is_back {
                self.before_game = None;
            }
        }
    }

    fn main_mode(&self, topology: &ScreenTopology) -> Option<(u16, u16, i64)> {
        let main = &self.last_roles.as_ref()?.primary.name;
        let mode = topology.find_output(main)?.current_mode.as_ref()?;
        Some((
            mode.width,
            mode.height,
            (mode.refresh_hz * 10.0).round() as i64,
        ))
    }

    /// A mirror leaves the mode of the main monitor alone. If that monitor is back in the mode from
    /// before a game, the game has ended, and what was recorded during it does not count any more.
    fn follow_end_of_game(&mut self, topology: &ScreenTopology) {
        let now = self.main_mode(topology);
        let ended = |before: &ScreenTopology| now.is_some() && self.main_mode(before) == now;
        if !self.before_game.as_ref().is_some_and(ended) {
            return;
        }
        let Some(before) = self.before_game.take() else {
            return;
        };
        let before = DisplaySnapshot::capture(&before);
        let original = self.original.as_mut().map(|o| &mut o.layout);
        for record in self.snapshot.as_mut().into_iter().chain(original) {
            for output in &mut record.outputs {
                if let Some(then) = before.find(&output.name) {
                    let is_primary = output.is_primary;
                    *output = OutputSnapshot {
                        is_primary,
                        ..then.clone()
                    };
                }
            }
        }
    }

    /// The user has arranged the outputs, so nobody has to put them back.
    fn forget_original(&mut self) {
        self.original = None;
        self.set_aside = None;
        self.before_game = None;
        self.backend.on_external_layout_change();
    }

    /// Resolves the roles. With `keep_primary` an automatic primary is recognised by name, because
    /// the outputs are mirrored or were just moved. So it is while the display server marks none of
    /// the active outputs: a guess from their positions could put the poster on the main monitor.
    /// `renamed` says that a configured primary missing among overlapping outputs may be one of
    /// them: Windows renames cloned outputs, and refusing to act would leave the user stuck in the
    /// mirror. Then automatic roles are used.
    fn resolve(
        &mut self,
        topology: &ScreenTopology,
        keep_primary: bool,
        renamed: bool,
    ) -> Result<MonitorRoles> {
        let known = self.known_primary(topology);
        if let Some(reason) = self.backend.primary_unknown() {
            let general = &self.config.general;
            let guesses = general.primary.eq_ignore_ascii_case("auto")
                && matches!(general.poster_outputs, PosterOutputsSpec::Auto);
            let is_active = |name: &str| topology.active_geometry(name).is_some();
            if guesses && !known.as_deref().is_some_and(is_active) {
                bail!(reason);
            }
        }
        let keep_known = keep_primary || !self.has_real_primary(topology);
        let resolve = |config: &Config, keep: bool| {
            resolve_roles_keeping_primary(topology, config, known.as_deref().filter(|_| keep))
        };

        let mut roles = match resolve(&self.config, keep_known) {
            Err(LayoutError::PrimaryNotFound(_))
                if renamed && topology.has_overlapping_outputs() =>
            {
                let mut automatic = self.config.clone();
                automatic.general.primary = "auto".into();
                automatic.general.poster_outputs = PosterOutputsSpec::Auto;
                resolve(&automatic, true)?
            }
            other => other?,
        };
        // Outputs the user mirrored: the display server may flag any of them as primary.
        let same_area = known.as_deref().is_some_and(|name| {
            name != roles.primary.name
                && topology
                    .active_geometry(name)
                    .zip(roles.primary.geometry)
                    .is_some_and(|(a, b)| a.overlaps(b))
        });
        if same_area && !keep_known {
            roles = resolve(&self.config, true).unwrap_or(roles);
        }
        let name = &roles.primary.name;
        if self.has_real_primary(topology) && !topology.has_overlapping_outputs()
            || !self.config.general.primary.eq_ignore_ascii_case("auto")
            || !matches!(self.config.general.poster_outputs, PosterOutputsSpec::Auto)
        {
            self.review_primary = false;
        }
        if !(keep_known || same_area) {
            self.known_primaries = vec![name.clone()];
        } else if roles.primary.geometry.is_some() && !self.known_primaries.contains(name) {
            self.known_primaries.push(name.clone());
        }
        Ok(roles)
    }

    fn known_primary(&self, topology: &ScreenTopology) -> Option<String> {
        let mut known = self.known_primaries.iter();
        known
            .find(|name| topology.active_geometry(name).is_some())
            .or(self.known_primaries.first())
            .cloned()
    }

    /// Whether the display server marks an active output as primary, and not just by a guess.
    fn has_real_primary(&self, topology: &ScreenTopology) -> bool {
        let marked = |o: &OutputInfo| o.connected && o.is_primary && o.geometry.is_some();
        !self.backend.primary_is_guessed() && topology.outputs.iter().any(marked)
    }

    fn update_snapshot(&mut self, topology: &ScreenTopology) {
        let mut snapshot = match &self.snapshot {
            Some(known) => known.refreshed(topology),
            None => DisplaySnapshot::capture(topology),
        };
        if !self.has_real_primary(topology) {
            // Positions are kept relative to the primary.
            if let Some(primary) = self.known_primary(topology) {
                for output in &mut snapshot.outputs {
                    output.is_primary = output.name == primary;
                }
            }
        }
        self.snapshot = Some(snapshot);
    }

    /// Outputs that came back and whose place is known.
    fn returned_outputs(&self) -> BTreeSet<String> {
        let recorded = |name: &str| {
            self.snapshot
                .as_ref()
                .is_some_and(|s| s.find(name).is_some())
        };
        self.notes
            .iter()
            .filter(|(name, note)| **note == Note::PluggedIn && recorded(name))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The layout to put back on quit if `topology` is changed now. For outputs that came back this
    /// is their recorded place: whether they are off or somewhere else in between is up to the
    /// display server, nobody has arranged them like that.
    fn layout_to_return_to(&self, topology: &ScreenTopology) -> OriginalLayout {
        let returned = self.returned_outputs();
        let mut original = OriginalLayout::capture(topology);
        let Some(snapshot) = self.snapshot.as_ref().filter(|_| !returned.is_empty()) else {
            return original;
        };
        let others = without(topology, &returned);
        original.mirrored = others.has_overlapping_outputs();
        original
            .switched_off
            .retain(|name| !returned.contains(name));
        original.layout = snapshot.refreshed(&others);
        let outputs = &mut original.layout.outputs;
        // Another output can have taken a recorded place. Whoever came back stays where it is then.
        let mut taken: Vec<Rect> = others.outputs.iter().filter_map(|o| o.geometry).collect();
        outputs.retain(|o| {
            if !returned.contains(&o.name) {
                return others.active_geometry(&o.name).is_some();
            }
            let free = !taken.iter().any(|area| area.overlaps(o.rect()));
            taken.push(o.rect());
            free
        });
        for output in outputs.iter_mut() {
            let now = topology.find_output(&output.name);
            output.is_primary = now.is_some_and(|o| o.is_primary);
        }
        if original.unplaced_primary.is_none() && !outputs.iter().any(|o| o.is_primary) {
            let marked = topology.outputs.iter().find(|o| o.is_primary);
            original.unplaced_primary = marked.map(|o| o.name.clone());
        }
        if !self.backend.supports_negative_origin() {
            let left = outputs.iter().map(|o| o.x).min().unwrap_or(0).min(0);
            let top = outputs.iter().map(|o| o.y).min().unwrap_or(0).min(0);
            for output in outputs {
                output.x = output.x.saturating_sub(left);
                output.y = output.y.saturating_sub(top);
            }
        }
        original
    }

    /// Forgets the original layout once nothing of Perdeon's change is left.
    fn settle_original(&mut self, topology: &ScreenTopology) {
        let compare_primary = !self.backend.primary_is_guessed();
        let back = self.original.as_ref().is_some_and(|original| {
            original.layout.outputs.iter().all(|rec| {
                topology.find_output(&rec.name).is_some_and(|now| {
                    rec.describes(now) && (!compare_primary || rec.is_primary == now.is_primary)
                })
            }) && topology.outputs.iter().all(|now| {
                let is_off = !now.connected || now.geometry.is_none();
                let recorded = original.layout.find(&now.name).is_some();
                let was_off = original.switched_off.contains(&now.name);
                // Outputs that came later are none of its business, unless Perdeon mirrored them.
                is_off || (!was_off && (recorded || stands_alone(topology, now)))
            })
        });
        if back {
            self.original = None;
        }
    }

    /// The primary flag belongs to the user. An output that only stands in for a primary that is
    /// off or unplugged does not get it, and a display server without a primary is left without one.
    /// Otherwise the flag would later look like the user's choice.
    fn keep_primary_flag(&self, topology: &ScreenTopology, mut plan: LayoutPlan) -> LayoutPlan {
        let holder = topology.outputs.iter().find(|o| o.is_primary);
        if self.backend.primary_is_guessed()
            || holder.is_some_and(|o| o.connected && o.geometry.is_some())
        {
            return plan;
        }
        // The main monitor gets back what it had. Another output that is switched on for the poster
        // does not, like a panel that was behind a closed lid when Perdeon started.
        let kept = holder.map_or(0, |o| o.id);
        let is_planned = plan.outputs.iter().any(|p| p.output_id == kept);
        let is_main = holder.is_some_and(|o| {
            self.known_primaries.first() == Some(&o.name)
                || (self.effective_mode == EffectiveMode::Mirror
                    && self.known_primaries.contains(&o.name)
                    && self.known_primaries.first().is_some_and(|name| {
                        !topology.find_output(name).is_some_and(|p| p.connected)
                    }))
        });
        if is_planned && !is_main {
            return plan;
        }
        mark_as_primary(&mut plan, kept);
        plan
    }

    /// Applies `plan` and reads the layout back until it shows the wanted result. An accepted
    /// request is no proof: some display servers report success and change nothing.
    fn change_layout(
        &mut self,
        topology: &ScreenTopology,
        plan: &LayoutPlan,
        goal: LayoutGoal,
    ) -> Result<(bool, ScreenTopology)> {
        let changed = match goal {
            LayoutGoal::Extended => self.backend.apply_layout_for_poster(topology, plan)?,
            LayoutGoal::Mirrored => self.backend.apply_layout_for_mirror(topology, plan)?,
            LayoutGoal::Original { mirrored } => self
                .backend
                .restore_original_layout(topology, plan, mirrored)?,
        };
        if !changed {
            return match layout_problem(topology, topology, plan, goal) {
                None => Ok((false, topology.clone())),
                Some(problem) => Err(anyhow!(problem)),
            };
        }

        let deadline = self.backend.now() + SETTLE_TIMEOUT;
        let mut previous: Option<ScreenTopology> = None;
        loop {
            let problem = match self.backend.query_topology() {
                Ok(fresh) => {
                    let problem = layout_problem(topology, &fresh, plan, goal);
                    let still_dark = plan.outputs.iter().any(|p| {
                        fresh
                            .find_output(&p.name)
                            .is_some_and(|o| o.connected && o.geometry.is_none())
                    });
                    // A server may round or refuse details of the plan. Then the layout counts as
                    // settled once it has changed and stopped changing.
                    let settled = is_plan_visible(&fresh, plan)
                        || (!still_dark && fresh != *topology && previous.as_ref() == Some(&fresh));
                    if problem.is_none() && (settled || self.backend.now() >= deadline) {
                        return Ok((true, fresh));
                    }
                    previous = Some(fresh);
                    problem
                }
                Err(err) => Some(err.to_string()),
            };
            if let Some(problem) = problem.filter(|_| self.backend.now() >= deadline) {
                return Err(NotShown(problem).into());
            }
            self.backend.pause(SETTLE_POLL);
        }
    }

    /// Brings outputs into the extended layout: all of `roles`, or only the poster outputs in
    /// `only`, next to the others as they are now.
    fn extend_layout(
        &mut self,
        topology: &ScreenTopology,
        mut roles: MonitorRoles,
        only: Option<(&BTreeSet<String>, DisplaySnapshot)>,
    ) -> Result<(bool, ScreenTopology)> {
        let negative_origin = self.backend.supports_negative_origin();
        let mut current = topology.clone();
        let mut changed = false;
        if let Some((names, _)) = &only {
            let (moving, others): (Vec<_>, Vec<_>) = std::mem::take(&mut roles.poster_outputs)
                .into_iter()
                .partition(|o| names.contains(&o.name));
            roles.poster_outputs = moving;
            roles.extra_working_outputs.extend(others);
        }
        loop {
            self.leave_out_switched_off(&mut roles);
            let snapshot = only.as_ref().map(|(_, now)| now).or(self.snapshot.as_ref());
            let plan = plan_poster_layout_with_origin(
                &current,
                &roles,
                &self.config.mirror,
                snapshot,
                negative_origin,
            )?;
            let plan = self.keep_primary_flag(&current, plan);
            let first_change = self.original.is_none() && !is_plan_visible(&current, &plan);
            if first_change {
                self.original = Some(self.layout_to_return_to(&current));
                self.persist_state();
            }
            let (applied, fresh) = match self.change_layout(&current, &plan, LayoutGoal::Extended) {
                Err(err) if err.is::<NotShown>() => {
                    self.pending_plan = Some((plan, self.backend.now() + REACTION_WINDOW));
                    return Err(err);
                }
                Err(err) if first_change => {
                    self.original = None; // refused, so there is nothing to undo
                    self.persist_state();
                    return Err(err);
                }
                other => other?,
            };
            if applied
                && plan
                    .outputs
                    .iter()
                    .any(|o| fresh.active_geometry(&o.name).is_none())
            {
                self.pending_plan = Some((plan, self.backend.now() + REACTION_WINDOW));
            }
            let renamed = only.is_none()
                && !changed
                && applied
                && output_names(&fresh) != output_names(&current);
            changed |= applied;
            current = fresh;
            if !renamed {
                return Ok((changed, current));
            }
            // Outputs got their own names back, so what is recorded about them can be used now.
            roles = self.resolve(&current, true, true)?;
        }
    }

    /// Outputs the user switched off are no part of a plan. If the primary is one of them, another
    /// active output takes its place, so the others have something to be arranged around.
    fn leave_out_switched_off(&self, roles: &mut MonitorRoles) {
        roles
            .poster_outputs
            .retain(|o| !self.is_switched_off(&o.name));
        if !self.is_switched_off(&roles.primary.name) {
            return;
        }
        for outputs in [&mut roles.extra_working_outputs, &mut roles.poster_outputs] {
            if let Some(active) = outputs.iter().position(|o| o.geometry.is_some()) {
                roles.primary = outputs.remove(active);
                return;
            }
        }
    }

    fn apply_poster(&mut self, force_redraw: bool, cause: Cause) -> Result<bool> {
        let topology = self.backend.query_topology()?;
        self.load_saved_state(&topology);
        let diff = self.observe(&topology);
        let leaving_mirror = self.effective_mode == EffectiveMode::Mirror;
        if diff.changed && leaving_mirror {
            self.follow_later();
        }
        let renamed = leaving_mirror || cause == Cause::Requested;
        let roles = match self.resolve(&topology, leaving_mirror, renamed) {
            Ok(roles) => roles,
            Err(err) => {
                if !leaving_mirror && !topology.has_overlapping_outputs() {
                    let new = self.notes.keys().filter(|name| self.is_new(name));
                    let new: BTreeSet<_> = new.cloned().collect();
                    self.update_snapshot(&without(&topology, &new));
                }
                self.uncover_all(&err);
                return Err(err);
            }
        };
        let mut planned = roles;
        planned
            .poster_outputs
            .retain(|o| !self.is_switched_off(&o.name));
        if renamed {
            self.claim_renamed_outputs(&topology, &mut planned);
        }
        let mirrored = is_currently_mirrored(&planned);

        let mut mirror_roles = planned.clone();
        self.leave_out_switched_off(&mut mirror_roles);
        if is_currently_mirrored(&mirror_roles) && !leaving_mirror && cause.is_reaction() {
            if let Some(late) = self.take_late_result(EffectiveMode::Mirror) {
                self.control_mode = late.control;
                self.snapshot = late.snapshot;
                self.original = late.original;
                return self.apply_mirror(Cause::Requested);
            }
        }

        // A primary that is off while the user looks at another output is a closed laptop panel,
        // unless it was plugged in just now. Only a mirror Perdeon made can have switched it off by
        // accident.
        let primary_is_off = planned.primary.geometry.is_none()
            && topology
                .outputs
                .iter()
                .any(|o| o.connected && o.geometry.is_some());
        if primary_is_off && !leaving_mirror {
            let name = planned.primary.name.clone();
            if self.notes.get(&name) != Some(&Note::PluggedIn) {
                self.notes.insert(name, Note::SwitchedOff);
            }
        }

        if leaving_mirror
            && diff.rearranged
            && !mirrored
            && !self.desktop_is_busy()
            && self.take_late_result(EffectiveMode::Poster).is_none()
        {
            self.forget_original(); // the user has extended the outputs already
        }
        let undo_mirror = leaving_mirror && (mirrored || self.original.is_some());
        let extend_all = undo_mirror || (mirrored && cause == Cause::Requested);
        let mut to_place = BTreeSet::new();
        if !undo_mirror {
            to_place = self.adopt_layout(&topology, &planned, &diff);
        }
        let shows_primary = |roles: &MonitorRoles, o: &OutputInfo| {
            o.geometry.is_some_and(|r| roles.covers_working_area(r))
        };
        let (mut splitting, mut mirrored_by_user) = (extend_all, false);
        for output in planned.poster_outputs.iter().filter(|_| !extend_all) {
            if shows_primary(&planned, output) {
                let placed = to_place.contains(&output.name);
                splitting |= placed && cause == Cause::DaemonStart && !primary_is_off;
                mirrored_by_user |= !placed;
            }
        }
        // The explicit restore policies ask for a certain mode at any time, not just after a mirror.
        let mut moving = self.outputs_in_another_mode(&planned);
        moving.extend(to_place.iter().cloned());

        let mut layout_changed = false;
        let mut fresh_topology = topology.clone();
        let mut unplaced = to_place.clone();
        if extend_all {
            unplaced.extend(planned.poster_outputs.iter().map(|o| o.name.clone()));
        }
        let mut problem = None;
        if extend_all || !(moving.is_empty() || primary_is_off || cause == Cause::Observe) {
            let only = (!extend_all).then(|| {
                let settled = without(&topology, &to_place);
                let now = match &self.snapshot {
                    Some(known) => known.refreshed(&settled),
                    None => DisplaySnapshot::capture(&settled),
                };
                (&moving, now)
            });
            match self.extend_layout(&topology, planned, only) {
                Ok((changed, fresh)) => {
                    layout_changed = changed;
                    unplaced.retain(|name| {
                        fresh
                            .find_output(name)
                            .is_some_and(|o| o.connected && o.geometry.is_none())
                    });
                    problem = unplaced.first().map(|name| still_off_problem(name));
                    if problem.is_some() {
                        self.expect_desktop_reaction(); // it may still come
                    }
                    fresh_topology = fresh;
                }
                Err(err) if splitting => return Err(self.extension_failed(err, leaving_mirror)),
                Err(err) => {
                    warn!(error = %err, "New output could not be placed; keeping the current layout");
                    if err.is::<NotShown>() {
                        self.expect_desktop_reaction(); // it may still come
                    }
                    problem = Some(err.to_string());
                    fresh_topology = self.backend.query_topology()?;
                }
            }
        } else if cause == Cause::Observe && !moving.is_empty() {
            problem = self.unfinished.clone();
        }

        let keep_primary = layout_changed || mirrored;
        let fresh_roles = match self.resolve(&fresh_topology, keep_primary, renamed) {
            Ok(roles) => roles,
            Err(err) => {
                // The mirror is gone, only the configured primary is not there.
                if !fresh_topology.has_overlapping_outputs() {
                    self.update_snapshot(&without(&fresh_topology, &unplaced));
                }
                self.effective_mode = EffectiveMode::Poster;
                self.last_topology = Some(fresh_topology);
                self.uncover_all(&err);
                self.persist_state();
                return Err(err);
            }
        };
        let still_mirrored = is_currently_mirrored(&fresh_roles);
        if splitting && still_mirrored && !mirrored_by_user {
            let problem = "The outputs still show the same picture after the layout change";
            return Err(self.extension_failed(NotShown(problem.into()).into(), leaving_mirror));
        }
        if problem.is_none() && !primary_is_off && cause != Cause::Observe {
            let refused = self
                .outputs_in_another_mode(&fresh_roles)
                .into_iter()
                .next();
            problem = refused.map(|name| format!("{name} does not run the configured mode"));
        }
        if !still_mirrored {
            self.update_snapshot(&without(&fresh_topology, &unplaced));
        }
        if problem.is_none() {
            self.settle_original(&fresh_topology);
        }

        let mode_changed = self.effective_mode != EffectiveMode::Poster;
        self.effective_mode = EffectiveMode::Poster;
        let artwork_ok = self.show_curtain(&fresh_topology, &fresh_roles, force_redraw);
        if fresh_roles.primary.geometry.is_some() {
            self.notes
                .retain(|name, note| *note == Note::SwitchedOff || unplaced.contains(name));
            for name in unplaced {
                self.notes.entry(name).or_insert(Note::PluggedIn);
            }
        }
        self.conclude(cause, &topology, fresh_topology, fresh_roles, problem);

        if mode_changed || layout_changed {
            info!(
                mode = "poster",
                randr_changed = layout_changed,
                artwork_ok,
                "Mod geçişi tamamlandı"
            );
        }
        Ok(mode_changed || layout_changed)
    }

    /// Bookkeeping common to both modes, once the mode is in effect. `problem` is what is left to do.
    fn conclude(
        &mut self,
        cause: Cause,
        before: &ScreenTopology,
        now: ScreenTopology,
        roles: MonitorRoles,
        problem: Option<String>,
    ) {
        // An output that was plugged in during the change is not news any more when its event comes.
        let (known, connected) = (output_names(before), output_names(&now));
        if connected.len() > known.len() {
            let new = connected.difference(&known);
            self.notes
                .extend(new.map(|name| (name.to_string(), Note::PluggedIn)));
        }
        self.unfinished = problem;
        if self.unfinished.is_none() {
            self.resync = RetryBackoff::default();
        }
        if !cause.is_reaction() {
            self.late = None; // the display server may still be on its way there
        }
        self.startup_converged = true;
        self.last_topology = Some(now);
        self.last_roles = Some(roles);
    }

    /// Active poster outputs that do not run the mode an explicit `restore_mode` asks for. Those
    /// that are mirrored are left alone, they have to share a mode with the primary.
    fn outputs_in_another_mode(&self, roles: &MonitorRoles) -> BTreeSet<String> {
        let mirror = &self.config.mirror;
        if mirror.restore_mode == RestoreMode::Snapshot {
            return BTreeSet::new();
        }
        let active = roles.poster_outputs.iter().filter(|o| {
            o.geometry
                .is_some_and(|area| !roles.covers_working_area(area))
        });
        active
            .filter(|o| {
                let wanted = select_restore_mode(o, &mirror.restore_mode, mirror.max_refresh, None);
                let running = o.current_mode.as_ref();
                wanted
                    .zip(running)
                    .is_some_and(|(wanted, running)| !alike(&wanted, running))
            })
            .map(|o| o.name.clone())
            .collect()
    }

    /// Takes over the layout as it is and returns the poster outputs that need a place: they were
    /// plugged in and are off, mirrored or not where they used to be, or the user switched them on
    /// without saying where.
    fn adopt_layout(
        &mut self,
        topology: &ScreenTopology,
        roles: &MonitorRoles,
        diff: &LayoutDiff,
    ) -> BTreeSet<String> {
        let mut returned = self.returned_outputs();
        returned.retain(|name| roles.poster_outputs.iter().any(|o| o.name == *name));
        // Judge outputs that come back by their recorded place, moved along with the primary.
        let expected = self
            .snapshot
            .as_ref()
            .map(|s| s.refreshed(&without(topology, &returned)));
        let to_place: BTreeSet<String> = roles
            .poster_outputs
            .iter()
            .filter(|output| {
                let arrived = self.is_new(&output.name);
                match output.geometry {
                    None => arrived,
                    Some(area) if roles.covers_working_area(area) => {
                        arrived || diff.switched_on.contains(&output.name)
                    }
                    Some(_) => {
                        returned.contains(&output.name)
                            && expected
                                .as_ref()
                                .and_then(|s| s.find(&output.name))
                                .is_some_and(|recorded| !recorded.describes(output))
                    }
                }
            })
            .map(|o| o.name.clone())
            .collect();

        let mirrored_by_user = roles.poster_outputs.iter().any(|o| {
            !to_place.contains(&o.name) && o.geometry.is_some_and(|r| roles.covers_working_area(r))
        });
        if !mirrored_by_user {
            self.update_snapshot(&without(topology, &to_place));
        }
        to_place
    }

    /// After a failed extension the outputs may still show the same picture. Only what is safe to
    /// cover stays covered, and nothing at all while the mode is still mirror.
    fn extension_failed(&mut self, err: anyhow::Error, leaving_mirror: bool) -> anyhow::Error {
        let now = self.backend.query_topology().ok();
        let roles = now
            .as_ref()
            .and_then(|t| self.resolve(t, true, leaving_mirror).ok());
        match (&now, &roles) {
            (Some(now), Some(roles)) if !leaving_mirror => {
                self.show_curtain(now, roles, false);
            }
            _ => self.drop_curtain(),
        }
        if now.is_some() {
            self.last_topology = now;
            self.last_roles = roles;
        }
        if leaving_mirror && err.is::<NotShown>() {
            let (snapshot, original) = (self.snapshot.clone(), self.original.clone());
            self.expect_late_result(EffectiveMode::Poster, snapshot, original);
        }
        err
    }

    fn expect_late_result(
        &mut self,
        mode: EffectiveMode,
        snapshot: Option<DisplaySnapshot>,
        original: Option<OriginalLayout>,
    ) {
        self.late = Some(LateResult {
            mode,
            control: self.control_mode,
            snapshot,
            original,
            until: self.backend.now() + REACTION_WINDOW,
        });
    }

    fn take_late_result(&mut self, mode: EffectiveMode) -> Option<LateResult> {
        let late = self.late.take()?;
        (late.mode == mode && self.backend.now() < late.until).then_some(late)
    }

    /// A working output that shows the same area as the primary, under a name nothing is recorded
    /// about, is a poster output that was renamed by being cloned.
    fn claim_renamed_outputs(&self, topology: &ScreenTopology, roles: &mut MonitorRoles) {
        let recorded = |name: &str| {
            self.snapshot
                .as_ref()
                .is_some_and(|s| s.find(name).is_some())
        };
        let unlisted = |name: &String| topology.find_output(name).is_none();
        if !roles.missing_configured_posters.iter().any(unlisted) {
            return;
        }
        let Some(primary) = roles.primary.geometry else {
            return;
        };
        let (renamed, working) = std::mem::take(&mut roles.extra_working_outputs)
            .into_iter()
            .partition(|o| {
                !recorded(&o.name) && o.geometry.is_some_and(|area| area.overlaps(primary))
            });
        roles.extra_working_outputs = working;
        roles.poster_outputs.extend::<Vec<OutputInfo>>(renamed);
    }

    /// Draws the posters and confines the pointer. Outputs that show part of the working area are
    /// left alone. Returns `false` if a poster could not be drawn.
    fn show_curtain(
        &mut self,
        topology: &ScreenTopology,
        roles: &MonitorRoles,
        force_redraw: bool,
    ) -> bool {
        let targets = roles.poster_targets();
        if targets.is_empty() {
            self.drop_curtain();
            if is_currently_mirrored(roles) {
                self.poster_problem = Some(PosterProblem {
                    unsupported: false,
                    reason: "The outputs are mirrored, so a poster would cover the main screen; \
                             request poster mode to extend them"
                        .into(),
                });
            }
            return true;
        }

        self.backend.set_window_guard(
            self.config.poster.is_strict(),
            self.config.poster.should_evacuate_windows(),
            roles.main_area(),
        );
        let drawn = self.sync_poster_targets(&targets, force_redraw);
        if let Err(err) = &drawn {
            warn!(
                error = %err,
                "Poster görseli çizilemedi; ekran genişletilmiş düzende ve fare hapsinde korunuyor"
            );
        }
        self.confine_pointer(topology, roles, false);
        drawn.is_ok()
    }

    /// Without a primary nobody knows which screen is safe to cover.
    fn uncover_all(&mut self, err: &anyhow::Error) {
        self.drop_curtain();
        self.poster_problem = Some(PosterProblem {
            unsupported: false,
            reason: err.to_string(),
        });
        self.last_roles = None;
    }

    fn drop_curtain(&mut self) {
        self.watchdog.protect(Vec::new());
        self.playback.stop();
        self.poster_problem = None;
        self.backend.set_window_guard(false, false, None);
        self.backend.disable_pointer_jail();
        self.backend.close_all_poster_windows();
    }

    fn confine_pointer(&mut self, topology: &ScreenTopology, roles: &MonitorRoles, rearm: bool) {
        let policy = self.effective_pointer_policy();
        let blocked: Vec<Rect> = roles.poster_targets().into_iter().map(|(_, r)| r).collect();
        let (Some(primary), false) = (roles.main_area(), blocked.is_empty()) else {
            return;
        };
        if policy == PointerPolicy::Disabled {
            if !rearm {
                self.backend.disable_pointer_jail();
            }
            return;
        }
        self.backend
            .set_pointer_guard(self.config.general.pointer_guard);
        let allowed = roles.allowed_pointer_rects();
        let screen = (topology.screen_width, topology.screen_height);
        let result = if rearm {
            self.backend
                .rearm_pointer_jail_with_policy(policy, primary, &allowed, &blocked, screen)
        } else {
            self.backend
                .enable_pointer_jail_with_policy(policy, primary, &allowed, &blocked, screen)
        };
        if let Err(err) = result {
            warn!(
                error = %err,
                rearm,
                "Fare hapsi etkinleştirilemedi (platform/izin kısıtı); poster yüzeyi korunuyor"
            );
        }
    }

    /// Mirrors the poster outputs. While already mirrored this follows what happens to the layout:
    /// outputs that join or come back are mirrored as well, and an extension by the user ends the
    /// mirror. Whether something is mirrored is decided by the layout, not by the stored mode.
    fn apply_mirror(&mut self, cause: Cause) -> Result<bool> {
        let mut topology = self.backend.query_topology()?;
        self.load_saved_state(&topology);
        let entering = self.effective_mode != EffectiveMode::Mirror;
        let reacting = !entering && cause.is_reaction();
        if reacting {
            topology = self.await_rest(topology)?;
        }
        let diff = self.observe(&topology);
        if diff.changed && !reacting {
            self.follow_later();
        }
        // The mirror has to be renewed for outputs that joined or came back, and when the desktop
        // answers a hotplug with a layout of its own.
        let renew = self.notes.keys().any(|name| self.is_new(name))
            || !diff.switched_on.is_empty()
            || (diff.changed && self.desktop_is_busy());
        let mut roles = match self.resolve(&topology, !entering, true) {
            // This mirror got by without the configured primary, and now it is gone.
            Err(err)
                if reacting
                    && !renew
                    && is_primary_missing(&err)
                    && diff
                        .before
                        .as_ref()
                        .is_some_and(|t| t.has_overlapping_outputs())
                    && !topology.has_overlapping_outputs() =>
            {
                return self.end_mirror_from_outside();
            }
            other => other?,
        };
        self.leave_out_switched_off(&mut roles);
        if !entering {
            self.last_roles = Some(roles.clone()); // even if the mirror cannot follow them
        }
        if entering && is_currently_mirrored(&roles) {
            // The mirror asked for before. What it replaced is still the layout to go back to.
            if let Some(late) = self.take_late_result(EffectiveMode::Mirror) {
                self.snapshot = late.snapshot;
                self.original = late.original;
            }
        }

        let origin = |o: &OutputInfo| o.geometry.map(|g| (g.x, g.y));
        let primary_at = origin(&roles.primary);
        let posters = &roles.poster_outputs;
        if reacting
            && primary_at.is_some()
            && posters.iter().any(|o| o.geometry.is_some())
            && !is_currently_mirrored(&roles)
        {
            if let Some(late) = self.take_late_result(EffectiveMode::Poster) {
                self.control_mode = late.control;
                return self.apply_poster(false, Cause::Requested);
            }
            // Switching on a third, independent working monitor may be delivered together
            // with the user separating the mirrored pair. Do not start sharing it again.
            let separated = diff.rearranged
                && !self.desktop_is_busy()
                && diff
                    .before
                    .as_ref()
                    .is_some_and(|t| t.has_overlapping_outputs())
                && !diff.switched_on.is_empty()
                && diff
                    .switched_on
                    .iter()
                    .all(|name| roles.extra_working_outputs.iter().any(|o| &o.name == name));
            if !renew || separated {
                return self.end_mirror_from_outside();
            }
        }
        if reacting && !diff.changed && !renew {
            self.unfinished = None; // only a look had failed
            self.resync = RetryBackoff::default();
            return Ok(false);
        }
        let together = primary_at.is_some() && posters.iter().all(|o| origin(o) == primary_at);
        if !entering && (renew || !reacting) {
            // They wait for the mirror from now on, however often it fails.
            for apart in posters.iter().filter(|o| origin(o) != primary_at) {
                let note = self.notes.entry(apart.name.clone());
                note.or_insert(Note::Waiting);
            }
        }
        // A mirror the user changed without ending it is their business.
        let in_place = !entering && ((reacting && !renew) || together);
        if cause == Cause::Observe && !in_place && !posters.is_empty() {
            return Ok(false);
        }

        let mut layout_changed = false;
        let mut fresh_topology = topology.clone();
        let mut still_off = None;
        if posters.is_empty() {
            self.drop_curtain();
        } else if !in_place {
            // Everything that can fail without touching the screens comes first.
            let plan = plan_mirror_layout_with_origin(
                &topology,
                &roles,
                self.backend.supports_negative_origin(),
            )?;
            let plan = self.keep_primary_flag(&topology, plan);
            let displays = display_set(&topology);
            if !together {
                let allowed = self.mirror_attempts.check(&displays);
                allowed.map_err(|err| anyhow!(err))?;
            }
            let previous = (self.original.clone(), self.snapshot.clone());
            if self.original.is_none() {
                self.original = Some(self.layout_to_return_to(&topology));
            }
            if (entering || self.snapshot.is_none()) && !is_currently_mirrored(&roles) {
                self.update_snapshot(&without(&topology, &self.returned_outputs()));
            }
            if let Err(err) = self.save(EffectiveMode::Mirror) {
                (self.original, self.snapshot) = previous;
                bail!("Mirroring refused, the recovery data could not be saved: {err}");
            }

            self.backend.set_window_guard(false, false, None);
            self.backend.disable_pointer_jail();
            let result = self.change_layout(&topology, &plan, LayoutGoal::Mirrored);
            let attempt = result.as_ref().map(|_| ()).map_err(|err| {
                if err.is::<NotShown>() || err.is::<ScreensDisturbed>() {
                    MirrorError::Failed(err.to_string())
                } else {
                    MirrorError::Refused(err.to_string())
                }
            });
            self.mirror_attempts
                .record(displays, &attempt, self.backend.now());
            match result {
                Ok((changed, fresh)) => {
                    layout_changed = changed;
                    let is_on = |o: &&OutputInfo| fresh.active_geometry(&o.name).is_some();
                    still_off = posters.iter().find(|o| !is_on(o)).map(|o| o.name.clone());
                    fresh_topology = fresh;
                    self.drop_curtain();
                }
                Err(err) => {
                    warn!(
                        error = %err,
                        "Ayna geçişi başarısız; fare hapsi ve poster koruması geri yükleniyor"
                    );
                    if !entering && err.is::<NotShown>() {
                        self.pending_plan = Some((plan, self.backend.now() + REACTION_WINDOW));
                    }
                    self.mirror_failed(&topology, previous.0, entering, err.is::<NotShown>());
                    return Err(err);
                }
            }
        }

        let fresh_roles = self.resolve(&fresh_topology, true, true).unwrap_or(roles);
        self.playback.stop();
        self.effective_mode = EffectiveMode::Mirror;
        // Without a main monitor that is on nothing was mirrored, and it still waits for its place.
        let main_off = fresh_roles.primary.geometry.is_none();
        let main = &fresh_roles.primary.name;
        self.notes
            .retain(|name, note| *note == Note::SwitchedOff || (main_off && name == main));
        let problem = still_off.map(|name| {
            self.expect_desktop_reaction(); // it may still come
            let problem = still_off_problem(&name);
            self.notes.insert(name, Note::PluggedIn);
            problem
        });
        self.conclude(cause, &topology, fresh_topology, fresh_roles, problem);

        if entering || layout_changed {
            info!(
                mode = "mirror",
                randr_changed = layout_changed,
                "Mod geçişi tamamlandı"
            );
        }
        Ok(entering || layout_changed)
    }

    /// A request has seen a change first. If it fails before it touches the layout, that change still
    /// has to be followed.
    fn follow_later(&mut self) {
        self.unfinished
            .get_or_insert_with(|| "Perdeon does not follow the changed layout yet".into());
    }

    /// Desktops and display servers may arrange the outputs in several steps. Before a change is
    /// taken for the user's decision it has to hold still, or turn out to be none.
    fn await_rest(&mut self, mut topology: ScreenTopology) -> Result<ScreenTopology> {
        let Some(known) = self.last_topology.clone() else {
            return Ok(topology);
        };
        if self.desktop_is_busy() || self.late.is_some() {
            return Ok(topology);
        }
        let started = self.backend.now();
        let mut still_since = started;
        while output_names(&topology) == output_names(&known)
            && !same_arrangement(&topology, &known)
            && self.backend.now() - still_since < SETTLE_TIMEOUT
            && self.backend.now() - started < SETTLE_TIMEOUT * 3
        {
            self.backend.pause(SETTLE_POLL);
            let now = self.backend.query_topology()?;
            if !same_arrangement(&now, &topology) {
                still_since = self.backend.now();
            }
            topology = now;
        }
        Ok(topology)
    }

    /// The user extended the outputs in the display settings. That counts like a request for poster
    /// mode, except that the layout is already the one they want.
    fn end_mirror_from_outside(&mut self) -> Result<bool> {
        info!("The outputs were extended by somebody else; leaving mirror mode");
        self.control_mode = ControlMode::ManualPoster;
        self.pending_mirror_confirmation = false;
        self.effective_mode = EffectiveMode::Poster;
        self.forget_original();
        self.apply_poster(false, Cause::Refresh)?;
        Ok(true)
    }

    /// A failed mirror must leave neither a half-changed layout nor an uncovered poster output.
    fn mirror_failed(
        &mut self,
        before: &ScreenTopology,
        previous_original: Option<OriginalLayout>,
        entering: bool,
        accepted: bool,
    ) {
        let mut now = self
            .backend
            .query_topology()
            .unwrap_or_else(|_| before.clone());
        let untouched = same_arrangement(before, &now);
        if !entering {
            if untouched && !accepted {
                self.original = previous_original;
            }
            self.last_topology = Some(now);
            return;
        }
        if !untouched {
            let layout = OriginalLayout::capture(before);
            match self.put_back(&now, &layout) {
                Ok(fresh) => now = fresh,
                Err(err) => {
                    warn!(error = %err, "Layout could not be put back after a failed mirror")
                }
            }
        }
        if untouched && accepted {
            let (snapshot, original) = (self.snapshot.clone(), self.original.clone());
            self.expect_late_result(EffectiveMode::Mirror, snapshot, original);
        }
        if untouched || same_arrangement(before, &now) {
            self.original = previous_original;
        }
        if let Ok(roles) = self.resolve(&now, true, false) {
            self.show_curtain(&now, &roles, false);
            self.last_roles = Some(roles);
        }
        self.last_topology = Some(now);
        self.persist_state();
    }

    /// Recreates `layout` for the outputs that are still connected, except those switched off since.
    fn put_back(
        &mut self,
        topology: &ScreenTopology,
        layout: &OriginalLayout,
    ) -> Result<ScreenTopology> {
        let mut off = layout.switched_off.clone();
        let since = self.notes.keys().filter(|name| self.is_switched_off(name));
        off.extend(since.cloned());
        let mut plan = plan_recorded_layout(
            topology,
            &layout.layout,
            &off,
            self.backend.supports_negative_origin(),
        )?;
        let was_primary = |name: &str| layout.layout.find(name).is_some_and(|o| o.is_primary);
        if !plan.outputs.iter().any(|p| was_primary(&p.name)) {
            if let Some(name) = &layout.unplaced_primary {
                // If it is gone, whoever has the flag now has taken over.
                let holder = topology.outputs.iter().find(|o| o.is_primary);
                // If the user switched off the old primary and its replacement
                // disappeared as well, respect the desktop's new active choice.
                let reassigned = self.is_switched_off(name)
                    && holder.is_some_and(|o| o.connected && o.geometry.is_some())
                    && self.snapshot.iter().flat_map(|s| &s.outputs).any(|o| {
                        o.is_primary
                            && !topology
                                .find_output(&o.name)
                                .is_some_and(|now| now.connected)
                    });
                let marked = topology
                    .find_output(name)
                    .filter(|o| o.connected && !reassigned);
                mark_as_primary(&mut plan, marked.or(holder).map_or(0, |o| o.id));
            } else {
                plan = self.keep_primary_flag(topology, plan);
            }
        }
        let nothing_to_switch_off = off
            .iter()
            .all(|name| topology.active_geometry(name).is_none());
        let primary_ok = self.backend.primary_is_guessed()
            || topology
                .outputs
                .iter()
                .find(|o| o.is_primary)
                .map_or(0, |o| o.id)
                == plan.primary_output_id;
        if is_plan_visible(topology, &plan) && nothing_to_switch_off && primary_ok {
            return Ok(topology.clone());
        }
        let goal = LayoutGoal::Original {
            mirrored: layout.mirrored,
        };
        let (_, fresh) = self.change_layout(topology, &plan, goal)?;
        Ok(fresh)
    }

    /// Undoes Perdeon's own layout change, unless the user rearranged the outputs since.
    fn restore_original(&mut self) -> Result<()> {
        if self.original.is_none() && self.set_aside.is_none() && self.late.is_none() {
            return Ok(());
        }
        let topology = self.backend.query_topology()?;
        let diff = self.observe(&topology);
        let mut leaving_mirror = self.effective_mode == EffectiveMode::Mirror;
        if !leaving_mirror && topology.has_overlapping_outputs() {
            if let Some(late) = self.take_late_result(EffectiveMode::Mirror) {
                self.original = late.original;
                leaving_mirror = true;
            }
        }
        let extended = leaving_mirror && diff.rearranged && !topology.has_overlapping_outputs();
        let Some(original) = self.original.clone().filter(|_| !extended) else {
            info!("The outputs were rearranged in the meantime; leaving the layout as it is");
            return Ok(());
        };
        info!("Restoring the display layout from before Perdeon changed it");
        let mut restored = self.put_back(&topology, &original);
        if let Ok(fresh) = &restored {
            if output_names(fresh) != output_names(&topology) {
                // Outputs got their own names back, so all of them can be matched with the record now.
                let fresh = fresh.clone();
                restored = self.put_back(&fresh, &original);
            }
        }
        let Err(err) = restored else {
            return Ok(());
        };
        if !leaving_mirror {
            // Nothing that was on then is connected any more, or everything was off.
            let nothing_left = matches!(
                err.downcast_ref::<LayoutError>(),
                Some(LayoutError::NoConnectedOutputs)
            );
            return if nothing_left { Ok(()) } else { Err(err) };
        }
        // Second best: an extended layout is still better than leaving the user in the mirror.
        warn!(error = %err, "Original layout could not be restored; extending the outputs instead");
        let now = self.backend.query_topology()?;
        let mut roles = self.resolve(&now, true, true)?;
        self.claim_renamed_outputs(&now, &mut roles);
        self.extend_layout(&now, roles, None).map(|_| ())
    }

    fn persist_state(&self) {
        if !self.state_loaded {
            return; // the file still holds what the previous run has left
        }
        if let Err(err) = self.save(self.effective_mode) {
            warn!(error = %err, path = %self.state_path.display(), "state.json kaydedilemedi");
        }
    }

    fn save(&self, mode: EffectiveMode) -> Result<(), StateError> {
        // The next start undoes a mirror. Without an original layout there is none.
        let mode = match self.original {
            Some(_) => mode,
            None => EffectiveMode::Poster,
        };
        // What the user has switched off since is only noted in memory.
        let mut original = self.original.clone();
        if let Some(original) = &mut original {
            let off = self.notes.keys().filter(|name| self.is_switched_off(name));
            original.switched_off.extend(off.cloned());
        }
        let mut state = PersistedState::new(mode, self.control_mode, self.snapshot.clone());
        if self.snapshot.is_some() || original.is_some() {
            state.joined_panel = self.joined_panel.clone();
            if mode == EffectiveMode::Poster
                && original
                    .as_ref()
                    .is_some_and(|o| o.switched_off.iter().any(|name| is_laptop_panel(name)))
            {
                if let Some(main) = self
                    .snapshot
                    .iter()
                    .flat_map(|s| &s.outputs)
                    .find(|o| o.is_primary && !is_laptop_panel(&o.name))
                {
                    state.dock_monitor = self
                        .backend
                        .monitor_identity(&main.name)
                        .map(|id| (main.name.clone(), id));
                }
            }
            state = state
                .with_original(original)
                .with_known_primaries(self.known_primaries.clone())
                .with_scales(self.backend.known_scales());
        }
        save_state(&self.state_path, &state)
    }
}

fn mark_as_primary(plan: &mut LayoutPlan, id: u32) {
    plan.primary_output_id = id;
    for output in &mut plan.outputs {
        output.is_primary = output.output_id == id;
    }
}

fn still_off_problem(name: &str) -> String {
    format!("{name} is still off, although the display server accepted it")
}

fn alike(a: &ModeInfo, b: &ModeInfo) -> bool {
    (a.width, a.height) == (b.width, b.height) && (a.refresh_hz - b.refresh_hz).abs() < 0.05
}

/// Whether an output shows the same part of the desktop in the same way.
fn same_place(a: &OutputInfo, b: &OutputInfo) -> bool {
    let same_mode = match (&a.current_mode, &b.current_mode) {
        (Some(a), Some(b)) => alike(a, b),
        (a, b) => a.is_none() == b.is_none(),
    };
    same_mode && a.geometry == b.geometry && a.rotation == b.rotation
}

/// Whether an output is on and shows a part of the desktop no other output shows.
fn stands_alone(topology: &ScreenTopology, output: &OutputInfo) -> bool {
    let mut others = topology.outputs.iter().filter(|o| o.name != output.name);
    output.geometry.is_some_and(|area| {
        !others.any(|o| o.connected && o.geometry.is_some_and(|other| other.overlaps(area)))
    })
}

/// Called only for identical sets of connected outputs.
fn translated(before: &ScreenTopology, after: &ScreenTopology) -> bool {
    let mut shift = None;
    let mut active = 0;
    for old in before.outputs.iter().filter(|o| o.connected) {
        let Some(now) = after.find_output(&old.name) else {
            return false;
        };
        if old.is_primary != now.is_primary || old.rotation != now.rotation {
            return false;
        }
        match (old.geometry, now.geometry) {
            (None, None) => continue,
            (Some(a), Some(b))
                if (a.width, a.height) == (b.width, b.height)
                    && old
                        .current_mode
                        .as_ref()
                        .zip(now.current_mode.as_ref())
                        .is_some_and(|(x, y)| alike(x, y)) =>
            {
                let delta = (
                    i32::from(b.x) - i32::from(a.x),
                    i32::from(b.y) - i32::from(a.y),
                );
                // A manual arrangement typically returns to the origin. Only
                // a gap left at the top or left suggests a transient output.
                if a.x < 0
                    || a.y < 0
                    || !matches!(delta, (1.., 0) | (0, 1..))
                    || *shift.get_or_insert(delta) != delta
                {
                    return false;
                }
                active += 1;
            }
            _ => return false,
        }
    }
    active > 1
}

fn same_arrangement(a: &ScreenTopology, b: &ScreenTopology) -> bool {
    let mut connected = a.outputs.iter().filter(|o| o.connected);
    output_names(a) == output_names(b)
        && connected.all(|o| {
            b.find_output(&o.name)
                .is_some_and(|other| same_place(o, other))
        })
}

/// Whether the outputs merely run in other modes than before, like during a full-screen game. That
/// can move their neighbours, but the same outputs are on, and the same ones are side by side.
fn only_modes_differ(a: &ScreenTopology, b: &ScreenTopology) -> bool {
    let in_other_mode = |o: &OutputInfo| {
        let mode = b.find_output(&o.name).and_then(|o| o.current_mode.as_ref());
        o.current_mode
            .as_ref()
            .zip(mode)
            .is_some_and(|(x, y)| !alike(x, y))
    };
    // Without a neighbour that makes room or needs it, an output keeps its corner.
    let is_in_place = |o: &OutputInfo, area: Option<Rect>| {
        let keeps = |a: (i32, i32), b: (i32, i32)| a.0 == b.0 || a.1 == b.1;
        let ends = |at: i16, size: u16| (i32::from(at), i32::from(at) + i32::from(size));
        o.geometry.zip(area).map_or(true, |(a, b)| {
            keeps(ends(a.x, a.width), ends(b.x, b.width))
                && keeps(ends(a.y, a.height), ends(b.y, b.height))
        })
    };
    let shared = |t: &ScreenTopology, x: &OutputInfo, y: &OutputInfo| {
        let areas = t.active_geometry(&x.name).zip(t.active_geometry(&y.name));
        areas.is_some_and(|(x, y)| x.overlaps(y))
    };
    let connected: Vec<_> = a.outputs.iter().filter(|o| o.connected).collect();
    output_names(a) == output_names(b)
        && connected.iter().any(|o| in_other_mode(o))
        && connected.iter().enumerate().all(|(i, o)| {
            let Some(other) = b.find_output(&o.name) else {
                return false;
            };
            let mut neighbours = connected.iter().filter(|p| p.name != o.name);
            (is_in_place(o, other.geometry) || neighbours.any(|p| in_other_mode(p)))
                && (o.geometry.is_some(), o.rotation, o.is_primary)
                    == (other.geometry.is_some(), other.rotation, other.is_primary)
                && connected[i + 1..]
                    .iter()
                    .all(|p| shared(a, o, p) == shared(b, o, p))
        })
}

/// The layout as it would be if the outputs in `names` were off.
fn without(topology: &ScreenTopology, names: &BTreeSet<String>) -> ScreenTopology {
    let mut rest = topology.clone();
    for output in &mut rest.outputs {
        if names.contains(&output.name) {
            output.geometry = None;
        }
    }
    rest
}

/// Whether there is nothing to act on until another output is plugged in.
fn is_primary_missing(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref(),
        Some(LayoutError::PrimaryNotFound(_) | LayoutError::NoConnectedOutputs)
    )
}

fn display_set(topology: &ScreenTopology) -> DisplaySet {
    let connected = topology.outputs.iter().filter(|o| o.connected);
    let on = connected.clone().filter(|o| o.geometry.is_some());
    DisplaySet {
        connected: connected.map(|o| o.name.clone()).collect(),
        on: on.map(|o| o.name.clone()).collect(),
    }
}

fn output_names(topology: &ScreenTopology) -> BTreeSet<&str> {
    topology
        .outputs
        .iter()
        .filter(|o| o.connected)
        .map(|o| o.name.as_str())
        .collect()
}

/// Why the layout read back does not show what was asked for. Outputs the display server does not
/// list under the planned name are skipped: some rename or hide an output while it is cloned.
fn layout_problem(
    before: &ScreenTopology,
    topology: &ScreenTopology,
    plan: &LayoutPlan,
    goal: LayoutGoal,
) -> Option<String> {
    let area = |name: &str| {
        topology
            .find_output(name)
            .map(|o| (name.to_string(), o.geometry))
    };
    let mut candidates = plan.outputs.iter();
    let primary = candidates.find(|p| p.is_primary).or(plan.outputs.first())?;
    let primary_area = match area(&primary.name) {
        Some((name, None)) => return Some(format!("{name} went dark after the layout change")),
        Some((_, geometry)) => geometry?,
        None => return None,
    };
    if matches!(goal, LayoutGoal::Original { .. }) {
        let stray = topology.outputs.iter().find(|o| {
            o.connected
                && o.geometry.is_some()
                && before.find_output(&o.name).is_some()
                && !plan.outputs.iter().any(|p| p.name == o.name)
        });
        if let Some(stray) = stray {
            return Some(format!("{} could not be switched off again", stray.name));
        }
    }
    plan.outputs
        .iter()
        .filter(|p| p.output_id != primary.output_id)
        .find_map(|p| {
            let (name, geometry) = area(&p.name)?;
            let shared = |r: Rect| r.overlaps(primary_area);
            let planned = Rect::new(p.x, p.y, p.width, p.height);
            let wants_mirror =
                planned.overlaps(Rect::new(primary.x, primary.y, primary.width, primary.height));
            match (goal, geometry) {
                (LayoutGoal::Mirrored, Some(r)) if wants_mirror && !shared(r) => Some(format!(
                    "{name} does not show the picture of {}, although the display server accepted it",
                    primary.name
                )),
                (LayoutGoal::Extended | LayoutGoal::Original { mirrored: false }, Some(r))
                    if !wants_mirror && shared(r) =>
                {
                    Some(format!("{name} still shows the picture of {}", primary.name))
                }
                _ => None,
            }
        })
}

impl OutputStatus {
    fn from_info(info: &OutputInfo) -> Self {
        Self {
            name: info.name.clone(),
            connected: info.connected,
            is_primary: info.is_primary,
            geometry: info.geometry,
            mode: info.current_mode.as_ref().map(ToString::to_string),
        }
    }
}
