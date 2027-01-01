//! A daemon without a screen: the real mode controller on top of a display server that can misbehave.
#![allow(dead_code)] // every test file uses its own part of it

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use perdeon::config::{Config, PosterConfig};
use perdeon::core::backend::{DisplayBackend, ScreensDisturbed};
use perdeon::core::control::{ApiError, ErrorCode};
use perdeon::core::types::{
    DisplaySnapshot, JailBackendKind, LayoutPlan, ModeInfo, OutputInfo, Rect, ScreenTopology,
};
use perdeon::modes::ModeController;
use perdeon::state::{load_state, PersistedState};
use perdeon::triggers::ProcessScanner;
use tempfile::TempDir;

pub struct Processes(pub Vec<String>);

impl ProcessScanner for Processes {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        let running = self.0.iter().filter(|p| watched.contains(p));
        running.cloned().collect()
    }
}

pub fn idle() -> Processes {
    Processes(Vec::new())
}

pub const FHD: (u16, u16) = (1920, 1080);
pub const HD: (u16, u16) = (1280, 720);
pub const UHD: (u16, u16) = (3840, 2160);

/// `(width, height, refresh)` triples become modes with ids unique to the output.
pub fn modes(output: u32, list: &[((u16, u16), f64)]) -> Vec<ModeInfo> {
    (1..)
        .zip(list)
        .map(|(n, ((width, height), refresh_hz))| ModeInfo {
            id: output * 100 + n,
            width: *width,
            height: *height,
            refresh_hz: *refresh_hz,
        })
        .collect()
}

pub fn output(
    id: u32,
    name: &str,
    list: &[((u16, u16), f64)],
    at: Option<(i16, i16)>,
) -> OutputInfo {
    let modes = modes(id, list);
    OutputInfo {
        id,
        name: name.into(),
        connected: true,
        is_primary: false,
        crtc: at.map(|_| id * 10),
        geometry: at.map(|(x, y)| Rect::new(x, y, modes[0].width, modes[0].height)),
        current_mode: at.map(|_| modes[0].clone()),
        preferred_mode: Some(modes[0].clone()),
        available_modes: modes,
        available_crtcs: vec![10, 20, 30],
        rotation: 1,
        mm_width: 500,
        mm_height: 300,
    }
}

pub type Change = fn(&mut Fake);

pub struct Fake {
    pub monitor_ids: std::collections::BTreeMap<String, String>,
    pub topology: ScreenTopology,
    /// Every layout request that changed something.
    pub changes: usize,
    /// Every layout request, refused or not.
    pub attempts: usize,
    pub last_plan: Option<LayoutPlan>,
    pub curtains: Vec<(String, Rect)>,
    pub jail: Option<Rect>,
    /// Accept mirror requests without acting on them.
    pub lie_about_mirror: bool,
    /// Accept requests to extend without acting on them.
    pub lie_about_extend: bool,
    /// Refuse every layout request.
    pub refuse: bool,
    /// Refuse every layout request after the screens have begun to change.
    pub refuse_visibly: bool,
    /// Refuse this many layout requests from now on.
    pub fail_next: usize,
    /// Do not answer the next questions about the layout.
    pub fail_queries: usize,
    /// How often it has answered them.
    pub looks: usize,
    /// Refuse every plan with this output.
    pub refuse_output: Option<&'static str>,
    /// An output that is plugged in while the next layout request is carried out.
    pub connect_during_change: Option<&'static str>,
    /// What happens on its own, after that many further looks at the layout.
    pub later: Vec<(usize, Change)>,
    pub negative_origin: bool,
    pub primary_is_guessed: bool,
    pub no_surface: Option<String>,
    /// `(real name, name while cloned)`, like Windows does it.
    pub rename_cloned: Vec<(&'static str, &'static str)>,
    pub external_changes: usize,
    /// A clock of its own, which moves only when the controller or the test waits.
    pub clock: Option<Instant>,
    /// Switch off what a plan leaves out, like X11. Others keep it on.
    pub switches_off_others: bool,
    /// Do not list connectors without a monitor, like GNOME.
    pub hides_unplugged: bool,
    /// Accept this many layout requests without acting on them.
    pub ignore_next: usize,
    /// Fail this many layout requests after the screens have begun to change.
    pub disturb_next: usize,
    /// How long the next accepted layout takes to appear.
    pub lag_next: Option<Duration>,
    /// A layout that was accepted and is on its way.
    pub pending: Option<(Instant, ScreenTopology)>,
}

impl Fake {
    pub fn new(mut outputs: Vec<OutputInfo>) -> Self {
        outputs[0].is_primary = true;
        let mut fake = Self {
            monitor_ids: Default::default(),
            topology: ScreenTopology {
                screen_width: 0,
                screen_height: 0,
                min_width: 320,
                max_width: 16384,
                min_height: 200,
                max_height: 16384,
                outputs,
            },
            changes: 0,
            attempts: 0,
            last_plan: None,
            curtains: Vec::new(),
            jail: None,
            lie_about_mirror: false,
            lie_about_extend: false,
            refuse: false,
            refuse_visibly: false,
            fail_next: 0,
            fail_queries: 0,
            looks: 0,
            refuse_output: None,
            connect_during_change: None,
            later: Vec::new(),
            negative_origin: false,
            primary_is_guessed: false,
            no_surface: None,
            rename_cloned: Vec::new(),
            external_changes: 0,
            clock: None,
            switches_off_others: false,
            hides_unplugged: false,
            ignore_next: 0,
            disturb_next: 0,
            lag_next: None,
            pending: None,
        };
        fake.fit_screen();
        fake
    }

    /// Laptop panel and an external monitor right of it that shares its resolution.
    pub fn pair() -> Self {
        Self::new(vec![
            output(1, "eDP-1", &[(FHD, 60.0)], Some((0, 0))),
            output(
                2,
                "HDMI-1",
                &[(UHD, 60.0), (UHD, 30.0), (FHD, 60.0)],
                Some((1920, 0)),
            ),
        ])
    }

    pub fn fit_screen(&mut self) {
        let areas = self.topology.outputs.iter().filter_map(|o| o.geometry);
        let (w, h) = areas.fold((0, 0), |(w, h), r| (w.max(r.right()), h.max(r.bottom())));
        self.topology.screen_width = w as u16;
        self.topology.screen_height = h as u16;
    }

    pub fn out(&mut self, name: &str) -> &mut OutputInfo {
        let outputs = &mut self.topology.outputs;
        outputs.iter_mut().find(|o| o.name == name).unwrap()
    }

    /// What the user does in the display settings.
    pub fn arrange(&mut self, name: &str, mode: usize, at: (i16, i16)) {
        let out = self.out(name);
        let mode = out.available_modes[mode].clone();
        out.geometry = Some(Rect::new(at.0, at.1, mode.width, mode.height));
        out.current_mode = Some(mode);
        let (own, id) = (out.crtc, out.id);
        let taken: Vec<u32> = self
            .topology
            .outputs
            .iter()
            .filter_map(|o| o.crtc)
            .collect();
        let free = (1..4)
            .map(|n| (id + n - 1) * 10)
            .map(|c| if c > 30 { c - 30 } else { c });
        let free = free.into_iter().find(|c| !taken.contains(c));
        self.out(name).crtc = own.or(free).or(Some(id * 10));
        self.fit_screen();
    }

    pub fn switch_off(&mut self, name: &str) {
        let out = self.out(name);
        out.geometry = None;
        out.current_mode = None;
        out.crtc = None;
        self.fit_screen();
    }

    pub fn unplug(&mut self, name: &str) {
        self.switch_off(name);
        self.out(name).connected = false;
    }

    pub fn area(&self, name: &str) -> Option<Rect> {
        self.topology.find_output(name).unwrap().geometry
    }

    pub fn refresh(&self, name: &str) -> f64 {
        let out = self.topology.find_output(name).unwrap();
        out.current_mode.as_ref().unwrap().refresh_hz
    }

    pub fn layout(&self) -> DisplaySnapshot {
        DisplaySnapshot::capture(&self.topology)
    }

    pub fn covered(&self) -> Vec<&str> {
        self.curtains.iter().map(|(n, _)| n.as_str()).collect()
    }

    pub fn show(&mut self, plan: &LayoutPlan, switch_off_others: bool) -> Result<bool> {
        self.attempts += 1;
        self.last_plan = Some(plan.clone());
        let refused = |name: &str| plan.outputs.iter().any(|o| o.name == name);
        if self.refuse || self.refuse_output.is_some_and(refused) {
            bail!("refused by the display server");
        }
        if self.refuse_visibly {
            let reason = ApiError::new(ErrorCode::DisplayBackendError, "refused half way");
            return Err(ScreensDisturbed::mark(reason.into()));
        }
        if self.fail_next > 0 {
            self.fail_next -= 1;
            bail!("refused for now");
        }
        if self.disturb_next > 0 {
            self.disturb_next -= 1;
            return Err(ScreensDisturbed::mark(anyhow!("refused half way")));
        }
        if self.ignore_next > 0 {
            self.ignore_next -= 1;
            return Ok(true);
        }
        if let Some(name) = self.connect_during_change.take() {
            self.out(name).connected = true;
        }
        self.pending = None; // the newer request counts
        let before = self.topology.clone();
        for out in &mut self.topology.outputs {
            out.is_primary = out.id == plan.primary_output_id;
            if let Some(p) = plan.outputs.iter().find(|p| p.output_id == out.id) {
                out.crtc = Some(p.crtc);
                out.geometry = Some(Rect::new(p.x, p.y, p.width, p.height));
                let mode = out.available_modes.iter().find(|m| m.id == p.mode_id);
                out.current_mode = mode.cloned();
                out.rotation = p.rotation;
            } else if switch_off_others || !out.connected {
                (out.geometry, out.current_mode, out.crtc) = (None, None, None);
            }
        }
        self.fit_screen();
        let overlapping = self.topology.has_overlapping_outputs();
        for (real, cloned) in &self.rename_cloned {
            let (from, to) = if overlapping {
                (real, cloned)
            } else {
                (cloned, real)
            };
            let mut outputs = self.topology.outputs.iter_mut();
            if let Some(out) = outputs.find(|o| o.name == *from) {
                out.name = to.to_string();
            }
        }
        let changed = self.topology != before;
        self.changes += usize::from(changed);
        if let Some(lag) = self.lag_next.take().filter(|_| changed) {
            let due = self.now() + lag;
            self.pending = Some((due, std::mem::replace(&mut self.topology, before)));
        }
        Ok(changed)
    }

    /// Shows a layout that was on its way.
    pub fn catch_up(&mut self) {
        if let Some((_, late)) = self.pending.take() {
            self.topology = late;
        }
    }
}

impl DisplayBackend for Fake {
    fn monitor_identity(&self, name: &str) -> Option<String> {
        self.monitor_ids.get(name).cloned()
    }

    fn query_topology(&mut self) -> Result<ScreenTopology> {
        if self.fail_queries > 0 {
            self.fail_queries -= 1;
            bail!("no answer");
        }
        self.looks += 1;
        for (looks, change) in std::mem::take(&mut self.later) {
            if looks > 0 {
                self.later.push((looks - 1, change));
            } else {
                change(self);
            }
        }
        let due = self.pending.as_ref().map(|(due, _)| *due);
        if due.is_some_and(|due| due <= self.now()) {
            self.catch_up();
        }
        let mut topology = self.topology.clone();
        topology
            .outputs
            .retain(|o| o.connected || !self.hides_unplugged);
        Ok(topology)
    }

    fn apply_layout_for_mirror(&mut self, _: &ScreenTopology, plan: &LayoutPlan) -> Result<bool> {
        if self.lie_about_mirror {
            self.attempts += 1;
            return Ok(true);
        }
        self.show(plan, self.switches_off_others)
    }

    fn apply_layout_for_poster(&mut self, _: &ScreenTopology, plan: &LayoutPlan) -> Result<bool> {
        if self.lie_about_extend {
            self.attempts += 1;
            return Ok(true);
        }
        self.show(plan, self.switches_off_others)
    }

    fn restore_original_layout(
        &mut self,
        _: &ScreenTopology,
        plan: &LayoutPlan,
        _mirrored: bool,
    ) -> Result<bool> {
        self.show(plan, true)
    }

    fn sync_poster_windows(
        &mut self,
        targets: &[(String, Rect)],
        _: &PosterConfig,
        _: bool,
    ) -> Result<()> {
        self.curtains = targets.to_vec();
        Ok(())
    }

    fn close_all_poster_windows(&mut self) {
        self.curtains.clear();
    }

    fn enable_pointer_jail(&mut self, primary: Rect, _: (u16, u16)) -> Result<()> {
        self.jail = Some(primary);
        Ok(())
    }

    fn disable_pointer_jail(&mut self) {
        self.jail = None;
    }

    fn poll_pointer_jail(&mut self) {}

    fn jail_status(&self) -> (bool, JailBackendKind, usize) {
        (self.jail.is_some(), JailBackendKind::Polling, 0)
    }

    fn has_active_poster_windows(&self) -> bool {
        !self.curtains.is_empty()
    }

    fn poster_window_outputs(&self) -> Vec<String> {
        self.curtains.iter().map(|(n, _)| n.clone()).collect()
    }

    fn poster_surface_unavailable(&self) -> Option<String> {
        self.no_surface.clone()
    }

    fn supports_negative_origin(&self) -> bool {
        self.negative_origin
    }

    fn primary_is_guessed(&self) -> bool {
        self.primary_is_guessed
    }

    fn on_external_layout_change(&mut self) {
        self.external_changes += 1;
    }

    fn shutdown(&mut self) {}

    fn now(&self) -> Instant {
        self.clock.unwrap_or_else(Instant::now)
    }

    fn pause(&mut self, duration: Duration) {
        match &mut self.clock {
            Some(clock) => *clock += duration,
            None => std::thread::sleep(duration),
        }
    }
}

pub struct Daemon {
    pub ctrl: ModeController<Fake>,
    pub state: PathBuf,
    _dir: TempDir,
}

pub const BASE: &str = "[poster]\nbackground = \"\"\n[triggers]\nprocesses = [\"meeting\"]\n";

impl Daemon {
    pub fn prepare(fake: Fake, extra: &str) -> Self {
        // Every write of the state file is synced, and only a RAM disk does that at once.
        let dir = TempDir::new_in("/dev/shm").or_else(|_| TempDir::new());
        let dir = dir.unwrap();
        let state = dir.path().join("state").join("state.json");
        Self {
            ctrl: ModeController::new(config(extra), fake, state.clone(), false),
            state,
            _dir: dir,
        }
    }

    pub fn start_with(fake: Fake, extra: &str) -> Self {
        let mut daemon = Self::prepare(fake, extra);
        daemon.ctrl.startup(&mut idle(), Instant::now()).unwrap();
        daemon
    }

    pub fn start(fake: Fake) -> Self {
        Self::start_with(fake, "")
    }

    pub fn server(&mut self) -> &mut Fake {
        self.ctrl.backend_mut()
    }

    /// Something else than Perdeon changes the layout, and the display server reports it.
    pub fn externally(&mut self, change: impl FnOnce(&mut Fake)) {
        change(self.ctrl.backend_mut());
        self.ctrl.on_topology_changed().unwrap();
    }

    /// `kill -9`: the screens stay as they are, the next daemon finds only the state file.
    pub fn crash_and_restart(mut self, extra: &str) -> Self {
        let mut survivor = Fake::new(vec![output(9, "x", &[(HD, 60.0)], None)]);
        std::mem::swap(&mut survivor, self.server());
        survivor.curtains.clear();
        survivor.jail = None;
        (survivor.changes, survivor.attempts) = (0, 0);
        self.ctrl = ModeController::new(config(extra), survivor, self.state.clone(), false);
        self
    }

    pub fn saved(&self) -> PersistedState {
        load_state(&self.state).unwrap().unwrap()
    }
}

pub fn config(extra: &str) -> Config {
    Config::parse_str(&format!("{BASE}{extra}")).unwrap()
}

pub const EXPLICIT: &str = "[general]\nprimary = \"eDP-1\"\nposter_outputs = [\"HDMI-1\"]\n";
