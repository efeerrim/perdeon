//! Random sequences of everything that can happen to the outputs while Perdeon runs: monitors that
//! come and go, a user at the display settings, requests, meetings, sleep, failures and crashes.
//!
//! The controller is the real one. The display server and the clock are simulated, so a seed always
//! gives the same run, and hours pass in milliseconds. After each step the timers of the daemon run
//! until nothing changes any more. Then [`World::check`] compares the screens with what the user
//! did, which the test keeps track of on its own.
//!
//! A failure prints the seed and the shortest sequence that still fails. `PERDEON_MODEL_SEED=n`
//! repeats one seed and shows every step, `PERDEON_MODEL_RUNS=n` changes the length of the long run:
//! `cargo test --release --test rc_layout_model_tests -- --ignored --nocapture`

mod layout_harness;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use layout_harness::*;
use perdeon::core::backend::DisplayBackend;
use perdeon::core::types::{
    ControlMode, EffectiveMode, ModeInfo, OutputInfo, Rect, RequestedMode, ScreenTopology,
};
use perdeon::modes::ModeController;
use perdeon::state::load_state;

/// What is wrong. The part before the colon names the broken rule.
type Broken = String;

const MAIN: usize = 0;
/// Longer than the time in which a rearrangement counts as the desktop's answer to a hotplug, from
/// the hotplug until the daemon has certainly seen it.
const DESKTOP_IS_BUSY: Duration = Duration::from_secs(12);

// --- What a run consists of -------------------------------------------------------------------------

/// Marsaglia's xorshift64*.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize) % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Server {
    /// Reports every change, switches off what a plan leaves out, lists empty connectors.
    X11,
    /// Is looked at every two seconds.
    Wayland,
    /// Windows and macOS: changes are reported, but Perdeon has to find out whether they are news.
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Marked {
    /// The display server knows a primary output.
    Flag,
    Nobody,
    /// The backend takes the output at the origin for the primary one.
    ByPosition,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum AtStart {
    On,
    Off,
    Unplugged,
    /// Shows the picture of the main monitor.
    Mirrored,
}

#[derive(Debug, Clone)]
struct Setup {
    server: Server,
    marked: Marked,
    /// The main monitor is a laptop panel.
    panel: bool,
    /// Main monitor, TV and perhaps a third one.
    outputs: Vec<AtStart>,
    tv_left: bool,
    hides_unplugged: bool,
    /// `general.primary` names the main monitor.
    primary_named: bool,
    /// `general.poster_outputs` names the TV, so the third monitor is one to work on.
    tv_named: bool,
    restore_mode: &'static str,
    poster_on_sleep: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Right,
    Left,
    Below,
    /// On top of the main monitor, or of another one for the main monitor itself.
    Mirrored,
}

/// How the desktop leaves the others when a monitor is unplugged.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leaves {
    /// X11 without a desktop: nothing happens, and the CRTC keeps running.
    Running,
    Dark,
    /// The others move up and one of them becomes the primary output.
    OthersMoveUp,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Unplug(usize, Leaves),
    /// Plugged in, but off or placed by the desktop.
    Plug(usize, Option<Spot>),
    SwitchOff(usize),
    SwitchOn(usize, Spot),
    Move(usize, Spot),
    /// Everything side by side.
    Extend,
    MakePrimary(usize),
    /// A game starts or ends.
    ToggleResolution(usize),
    Ask(RequestedMode),
    Meeting(bool),
    Session(bool),
    Lock,
    Unlock,
    Sleep,
    /// `true` if the desktop extends the outputs on the way.
    WakeUp(bool),
    /// The next layout requests are refused, fail half way, are ignored or take their time.
    Refuse(usize),
    Disturb(usize),
    Ignore(usize),
    Delay(u64),
    /// The next questions about the layout get no answer.
    Silence(usize),
    CrashAndRestart,
}

/// How much time passes before the next step.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Then {
    Millis(u64),
    /// Until nothing changes any more. Then everything has to be in order.
    Rest,
}

#[derive(Debug, Clone)]
struct Case {
    setup: Setup,
    steps: Vec<(Step, Then)>,
}

impl Case {
    fn random(seed: u64) -> Self {
        let r = &mut Random::new(seed);
        let server = r.pick(&[Server::X11, Server::X11, Server::Wayland, Server::Native]);
        let marked = match server {
            Server::X11 => r.pick(&[Marked::Flag, Marked::Flag, Marked::Nobody]),
            Server::Wayland => r.pick(&[Marked::Flag, Marked::ByPosition]),
            Server::Native => Marked::Flag,
        };
        use AtStart::*;
        let mut outputs = vec![
            r.pick(&[On, On, On, On, On, Off, Unplugged]),
            r.pick(&[On, On, On, Off, Unplugged, Mirrored]),
        ];
        if r.below(5) < 3 {
            outputs.push(r.pick(&[On, Off, Unplugged, Unplugged, Mirrored]));
        }
        if !outputs.contains(&On) {
            outputs[r.below(2)] = On;
        }
        let setup = Setup {
            server,
            marked,
            panel: r.below(2) == 0,
            tv_left: r.below(4) == 0,
            hides_unplugged: server != Server::X11 && r.below(2) == 0,
            primary_named: r.below(3) == 0,
            tv_named: r.below(4) == 0,
            restore_mode: r.pick(&["snapshot", "snapshot", "max", "1920x1080@60"]),
            poster_on_sleep: r.below(2) == 0,
            outputs,
        };
        let length = 1 + r.below(9);
        let steps = (0..length)
            .map(|_| (Step::random(r, setup.outputs.len()), Then::random(r)))
            .collect();
        Self { setup, steps }
    }

    /// Like this case, but simpler in one respect.
    fn simpler(&self) -> Vec<Self> {
        let mut simpler = Vec::new();
        let mut add = |change: &dyn Fn(&mut Self)| {
            let mut case = self.clone();
            change(&mut case);
            if format!("{case:?}") != format!("{self:?}") {
                simpler.push(case);
            }
        };
        let n = self.steps.len();
        for length in [n / 2, n / 4, 1] {
            for start in (0..n).filter(|_| length > 0) {
                add(&|c| drop(c.steps.drain(start..(start + length).min(n))));
            }
        }
        for i in 0..n {
            add(&|c| c.steps[i].1 = Then::Rest);
        }
        add(&|c| c.setup.outputs.truncate(2));
        for i in 0..self.setup.outputs.len() {
            add(&|c| c.setup.outputs[i] = AtStart::On);
        }
        add(&|c| c.setup.server = Server::X11);
        add(&|c| c.setup.marked = Marked::Flag);
        add(&|c| c.setup.restore_mode = "snapshot");
        add(&|c| c.setup.panel = false);
        add(&|c| c.setup.tv_left = false);
        add(&|c| c.setup.hides_unplugged = false);
        add(&|c| c.setup.primary_named = false);
        add(&|c| c.setup.tv_named = false);
        add(&|c| c.setup.poster_on_sleep = false);
        simpler
    }
}

impl Step {
    fn random(r: &mut Random, outputs: usize) -> Self {
        let spot = |r: &mut Random| r.pick(&[Spot::Right, Spot::Left, Spot::Below, Spot::Mirrored]);
        let any = r.below(outputs);
        match r.below(40) {
            0..=4 => Self::Unplug(
                any,
                r.pick(&[
                    Leaves::Running,
                    Leaves::Dark,
                    Leaves::Dark,
                    Leaves::OthersMoveUp,
                ]),
            ),
            5..=10 => {
                let placed = Some(spot(r));
                Self::Plug(any, r.pick(&[None, None, placed]))
            }
            11..=12 => Self::SwitchOff(any),
            13..=14 => Self::SwitchOn(any, spot(r)),
            15..=16 => Self::Move(any, spot(r)),
            17..=18 => Self::Extend,
            19 => Self::MakePrimary(any),
            20..=21 => Self::ToggleResolution(r.pick(&[MAIN, any])),
            22..=24 => Self::Ask(RequestedMode::Mirror),
            25..=26 => Self::Ask(RequestedMode::Poster),
            27 => Self::Ask(RequestedMode::Auto),
            28..=29 => Self::Meeting(true),
            30 => Self::Meeting(false),
            31 => Self::Session(r.below(2) == 0),
            32 => r.pick(&[Self::Lock, Self::Unlock]),
            33 => Self::Sleep,
            34 => Self::WakeUp(r.below(2) == 0),
            35 => Self::Refuse(1 + r.below(8)),
            36 => r.pick(&[
                Self::Disturb(1),
                Self::Disturb(3),
                Self::Ignore(1),
                Self::Ignore(2),
            ]),
            37 => Self::Delay(r.pick(&[300, 1500, 2500, 3500])),
            38 => Self::Silence(1 + r.below(4)),
            _ => Self::CrashAndRestart,
        }
    }
}

impl Then {
    fn random(r: &mut Random) -> Self {
        match r.below(10) {
            0 => Self::Millis(0),
            1 => Self::Millis(200),
            2 => Self::Millis(1000),
            3 => Self::Millis(3000),
            _ => Self::Rest,
        }
    }
}

// --- The world Perdeon runs in ----------------------------------------------------------------------

/// How the user wants an output to be, as far as that is known.
#[derive(Debug, Clone, Default, PartialEq)]
struct Wish {
    on: Option<bool>,
    place: Option<(Rect, ModeInfo)>,
}

/// Everything about the layout that is up to the user.
#[derive(Debug, Clone, Default)]
struct Wishes {
    /// The user has changed a mode since Perdeon arranged the outputs. If that was a game, a quit
    /// puts everything back after it. If not, everything may stay as it is, and nobody can tell.
    may_stay: bool,
    outputs: BTreeMap<String, Wish>,
    /// Outputs that show the same picture because the user, or their desktop, wanted that.
    mirrored: BTreeSet<(String, String)>,
}

/// What the user wants, and which output is the main monitor, is marked, or was marked but off.
#[derive(Clone)]
struct Intent {
    wishes: Wishes,
    marked: (Option<String>, Option<String>, Option<String>),
}

struct World {
    d: Daemon,
    setup: Setup,
    names: Vec<&'static str>,
    config: String,
    wishes: Wishes,
    /// The output the user has marked as primary.
    flag: Option<String>,
    /// The one that had the mark when Perdeon started with the lid closed.
    closed_panel: Option<String>,
    /// The monitor that must never be covered while it is on.
    main: Option<String>,
    /// Switched off by the user while connected.
    user_off: BTreeSet<String>,
    control: ControlMode,
    meeting: bool,
    session: bool,
    locked: bool,
    asleep: bool,
    /// The user has changed the mirror without ending it.
    mirror_changed: bool,
    /// Something was made to fail. Until a request succeeds, Perdeon may have given up.
    trouble: bool,
    busy_until: Instant,
    /// Somebody changed the layout, and the daemon has not looked since. These were the wishes before.
    unseen: Option<Intent>,
    /// The layout the daemon knows, and which outputs were switched off by the user then.
    seen: (ScreenTopology, BTreeSet<String>),
    /// The wishes and the screens from before a game changed the resolution.
    before_game: Option<(Wishes, Vec<OutputInfo>)>,
    // The timers of the daemon.
    reported: ScreenTopology,
    event_at: Option<Instant>,
    /// Outputs unplugged since the daemon looked last.
    gone_unseen: BTreeSet<String>,
    /// The user has done something else before the daemon saw that they ended the mirror.
    unsure_of_control: bool,
    /// The daemon has not been able to look at the layout since it was started.
    blind: bool,
    /// The desktop has marked another output because the main monitor is unplugged.
    has_heir: bool,
    next_poll: Instant,
    next_housekeeping: Instant,
    reconcile: VecDeque<Instant>,
}

fn on(topology: &ScreenTopology) -> impl Iterator<Item = &OutputInfo> {
    let outputs = topology.outputs.iter();
    outputs.filter(|o| o.connected && o.geometry.is_some())
}

fn is_connected(topology: &ScreenTopology, name: &str) -> bool {
    topology.find_output(name).is_some_and(|o| o.connected)
}

fn flagged(topology: &ScreenTopology) -> Option<String> {
    let mut outputs = topology.outputs.iter();
    outputs.find(|o| o.is_primary).map(|o| o.name.clone())
}

fn overlaps(topology: &ScreenTopology) -> BTreeSet<(String, String)> {
    let mut pairs = BTreeSet::new();
    for a in on(topology) {
        for b in on(topology).filter(|b| b.name > a.name) {
            if a.geometry.unwrap().overlaps(b.geometry.unwrap()) {
                pairs.insert((a.name.clone(), b.name.clone()));
            }
        }
    }
    pairs
}

fn same_mode(a: &ModeInfo, b: &ModeInfo) -> bool {
    (a.width, a.height) == (b.width, b.height) && (a.refresh_hz - b.refresh_hz).abs() < 0.05
}

/// The same outputs are on and show the same things to each other, only in other modes.
fn only_modes_differ(a: &ScreenTopology, b: &ScreenTopology) -> bool {
    let names = |t: &ScreenTopology| on(t).map(|o| o.name.clone()).collect::<Vec<_>>();
    let modes = |t: &ScreenTopology| on(t).map(|o| o.current_mode.clone()).collect::<Vec<_>>();
    (names(a), flagged(a), overlaps(a)) == (names(b), flagged(b), overlaps(b))
        && modes(a) != modes(b)
}

fn describe(topology: &ScreenTopology) -> String {
    let mut text = String::new();
    for o in &topology.outputs {
        let place = o.geometry.map_or("off".into(), |g| g.to_string());
        let plug = if o.connected { "" } else { " unplugged" };
        let flag = if o.is_primary { "*" } else { "" };
        let hz = o.current_mode.as_ref().map_or(0.0, |m| m.refresh_hz);
        let _ = write!(text, "{}{flag}{plug} {place}@{hz}  ", o.name);
    }
    text
}

impl World {
    fn new(setup: &Setup) -> Result<Self, Broken> {
        let main = if setup.panel { "eDP-1" } else { "DP-1" };
        let names = [main, "HDMI-1", "DP-3"][..setup.outputs.len()].to_vec();
        let mut fake = Fake::new(vec![
            output(1, main, &[(FHD, 60.0), (HD, 60.0)], None),
            output(
                2,
                "HDMI-1",
                &[(UHD, 60.0), (UHD, 30.0), (FHD, 60.0), (HD, 60.0)],
                None,
            ),
            output(3, "DP-3", &[(HD, 60.0), (FHD, 60.0)], None),
        ]);
        fake.topology.outputs.truncate(names.len());
        // The model moves and reconnects the same physical monitors. Replacement on the
        // same port and monitors without serials are exercised by rc_layout_sequence_tests.
        for output in &fake.topology.outputs {
            fake.monitor_ids
                .insert(output.name.clone(), format!("monitor-{}", output.id));
        }
        fake.clock = Some(Instant::now());
        fake.switches_off_others = setup.server == Server::X11;
        fake.hides_unplugged = setup.hides_unplugged;
        fake.negative_origin = setup.server == Server::Native;
        fake.primary_is_guessed = setup.marked == Marked::ByPosition;

        // Those that are on by themselves come first, the others can only join them.
        for (name, at) in names.iter().zip(&setup.outputs) {
            if *at == AtStart::Unplugged {
                fake.out(name).connected = false;
            } else if *at == AtStart::On {
                let left = setup.tv_left && *name == "HDMI-1";
                let spot = if left { Spot::Left } else { Spot::Right };
                place(&mut fake, name, spot, setup.marked);
            }
        }
        for (name, at) in names.iter().zip(&setup.outputs) {
            if *at == AtStart::Mirrored {
                place(&mut fake, name, Spot::Mirrored, setup.marked);
            }
        }
        let flagged = names.iter().zip(&setup.outputs);
        let flagged = flagged.clone().find(|(_, at)| **at != AtStart::Unplugged);
        let flag = flagged.map(|(name, _)| name.to_string());
        let flag = flag.filter(|_| setup.marked == Marked::Flag);
        set_flag(&mut fake, flag.as_deref(), setup.marked);

        let mut config = format!(
            "[mirror]\nrestore_mode = \"{}\"\n[general]\nposter_on_sleep = {}\n",
            setup.restore_mode, setup.poster_on_sleep
        );
        if setup.primary_named {
            let _ = writeln!(config, "primary = \"{main}\"");
        }
        if setup.tv_named {
            config.push_str("poster_outputs = [\"HDMI-1\"]\n");
        }

        let now = fake.now();
        let reported = fake.topology.clone();
        let mut world = Self {
            d: Daemon::prepare(fake, &config),
            setup: setup.clone(),
            names,
            config,
            wishes: Wishes::default(),
            flag,
            closed_panel: None,
            main: None,
            user_off: BTreeSet::new(),
            control: ControlMode::Auto,
            meeting: false,
            session: false,
            locked: false,
            asleep: false,
            mirror_changed: false,
            trouble: false,
            busy_until: now,
            unseen: None,
            seen: (reported.clone(), BTreeSet::new()),
            before_game: None,
            reported,
            event_at: None,
            gone_unseen: BTreeSet::new(),
            unsure_of_control: false,
            blind: false,
            has_heir: false,
            next_poll: now,
            next_housekeeping: now,
            reconcile: VecDeque::new(),
        };
        for name in world.names.clone() {
            world.wishes.outputs.insert(name.into(), Wish::default());
        }
        world.adopt();
        if on(world.screens()).next().is_none() {
            // Nobody wants that back, so a quit leaves on what Perdeon has switched on.
            world.wishes = Wishes::default();
            for name in world.names.clone() {
                world.wishes.outputs.insert(name.into(), Wish::default());
            }
        }
        world.start()?;
        Ok(world)
    }

    fn now(&self) -> Instant {
        self.d.ctrl.backend().now()
    }

    fn screens(&self) -> &ScreenTopology {
        &self.d.ctrl.backend().topology
    }

    fn area(&self, name: &str) -> Option<Rect> {
        self.screens().active_geometry(name)
    }

    /// The daemon comes up. Its first look decides who the main monitor is if nobody says so.
    fn start(&mut self) -> Result<(), Broken> {
        let is_on = |world: &Self, name: &Option<String>| {
            name.as_deref().is_some_and(|n| world.area(n).is_some())
        };
        let (flag_is_on, main_is_on) = (is_on(self, &self.flag), is_on(self, &self.main));
        let (seen, off) = (self.seen.0.clone(), std::mem::take(&mut self.user_off));
        let main_is_gone = matches!(&self.main, Some(name) if !is_connected(self.screens(), name));
        let was_gone = |world: &Self, name: &String| {
            !is_connected(world.screens(), name) || !is_connected(&seen, name)
        };
        let mut processes = self.processes();
        let _ = self.act("start", |c, now| c.startup(&mut processes, now).map(|_| ()))?;
        if self.setup.primary_named {
            self.main = Some(self.names[MAIN].into());
        } else if flag_is_on {
            self.main = self.flagged_main();
        } else if main_is_on || main_is_gone {
            // It stays the main monitor, even if another one stands in for it.
        } else {
            // The lid is closed, or nobody has marked a primary output. An output that is off when
            // Perdeon starts gets a poster, whatever it was before.
            let status = self.d.ctrl.status(self.now());
            let main = status.primary.map(|p| p.name);
            // An output that is named for the poster only stands in for it.
            let is_real = |n: &String| self.area(n).is_some() && !self.is_for_poster(n);
            let main = main.filter(is_real);
            // The marked one takes over again as soon as it is back, or the mirror is undone after all.
            let gone = self.flag.as_ref().is_some_and(|name| was_gone(self, name));
            let is_final =
                !gone && !self.trouble && self.d.ctrl.effective_mode() == EffectiveMode::Poster;
            self.main = main.filter(|_| is_final);
            // After a crash the main monitor is switched on again.
            let is_back = is_on(self, &self.flag) && self.flag == flagged(self.screens());
            if self.main.is_some() && self.flag.is_some() && !is_back {
                self.closed_panel = self.flag.take();
                self.flag = flagged(self.screens());
                // If the user has switched it off, the other one may keep the flag.
                self.wishes.may_stay |= off
                    .iter()
                    .any(|name| self.closed_panel.as_ref() == Some(name));
            }
        }
        // Nothing is placed around a main monitor that is off, and later it is not new any more.
        let main = self.d.ctrl.status(self.now()).primary.map(|p| p.name);
        if let Some(main) = main.filter(|name| self.area(name).is_none()) {
            self.user_off.insert(main.clone());
            self.seen.1.insert(main);
        }
        Ok(())
    }

    /// The marked output, unless the config says that it is for the poster.
    fn flagged_main(&self) -> Option<String> {
        self.flag.clone().filter(|name| !self.is_for_poster(name))
    }

    fn is_for_poster(&self, name: &str) -> bool {
        self.setup.tv_named && name == "HDMI-1"
    }

    fn processes(&self) -> Processes {
        Processes(
            self.meeting
                .then(|| "meeting".to_string())
                .into_iter()
                .collect(),
        )
    }

    // --- Time ----------------------------------------------------------------------------------------

    /// Calls the controller. Whatever it does, it must not turn off what the user looks at.
    fn act<T>(
        &mut self,
        what: &str,
        call: impl FnOnce(&mut ModeController<Fake>, Instant) -> T,
    ) -> Result<T, Broken> {
        let before = self.screens().clone();
        let now = self.now();
        let looks = self.d.server().looks;
        let result = call(&mut self.d.ctrl, now);
        if self.d.server().looks > looks {
            self.has_seen(&before);
        }
        self.nothing_went_dark(what, &before)?;
        let late = self.d.server().pending.as_ref();
        if late.is_some_and(|(_, layout)| overlaps(layout).is_empty()) {
            // Shown after the daemon has given up, so it counts as the user's.
            self.forget_what_was_on();
            self.forget_places();
            self.wishes.may_stay = true;
        }
        Ok(result)
    }

    /// The daemon waits for a late mirror until the next request. Then it counts as the user's.
    fn forget_late_mirror(&mut self) {
        let late = self.d.server().pending.as_ref();
        if let Some(late) = late.map(|(_, layout)| overlaps(layout)) {
            self.forget_what_was_on();
            self.forget_places();
            self.wishes.may_stay = true;
            self.wishes.mirrored.extend(late);
        }
    }

    /// The daemon has seen the layout `now`, and what it made of it.
    fn has_seen(&mut self, now: &ScreenTopology) {
        self.gone_unseen.clear();
        self.blind = false;
        let after = (self.screens().clone(), self.user_off.clone());
        let (seen, off) = std::mem::replace(&mut self.seen, after);
        for name in self.user_off.clone().difference(&off) {
            if seen.active_geometry(name).is_none() {
                // Switched on and off again, but to the daemon it was off all the time.
                self.user_off.remove(name);
                self.wishes.outputs.get_mut(name).unwrap().on = None;
            }
        }
        self.seen.1.clone_from(&self.user_off);
        let Some(intent) = self.unseen.take() else {
            return;
        };
        let marks_another = flagged(&seen) != flagged(now) && self.setup.marked == Marked::Flag;
        if !self.differs(&seen, now) {
            // There and back again.
            self.wishes = intent.wishes;
            (self.main, self.flag, self.closed_panel) = intent.marked;
        } else if self.unsure_of_control
            && (only_modes_differ(&seen, now) || self.is_partly_mirrored(now))
        {
            // Several changes that look like a game all in all do not count as an arrangement, nor
            // do those that leave a part of the mirror as it was.
            self.or_as_well(&intent.wishes);
        }
        let is_on = flagged(now).is_some_and(|name| now.active_geometry(&name).is_some());
        if marks_another && !(overlaps(now).is_empty() && is_on) {
            // It may be the display server that has marked another output of the new mirror, and one
            // that is off or gone looks as if it had been marked long ago.
            (self.main, self.flag) = (None, None);
        }
    }

    fn is_partly_mirrored(&self, screens: &ScreenTopology) -> bool {
        self.d.ctrl.effective_mode() == EffectiveMode::Mirror && !overlaps(screens).is_empty()
    }

    /// Whether the display settings show another layout. A flag that only follows the positions is
    /// not a part of it.
    fn differs(&self, a: &ScreenTopology, b: &ScreenTopology) -> bool {
        let is_flag = self.setup.marked == Marked::Flag;
        a.outputs.iter().zip(&b.outputs).any(|(a, b)| {
            (a.connected, a.geometry, &a.current_mode) != (b.connected, b.geometry, &b.current_mode)
                || (is_flag && a.is_primary != b.is_primary)
        })
    }

    fn nothing_went_dark(&self, what: &str, before: &ScreenTopology) -> Result<(), Broken> {
        let lost = on(before).find(|o| self.area(&o.name).is_none());
        let Some(lost) = lost else {
            return Ok(());
        };
        let wanted = self.wishes.outputs[&lost.name].on == Some(true);
        if wanted || on(self.screens()).next().is_none() {
            return Err(format!("switched off by Perdeon: {} ({what})", lost.name));
        }
        Ok(())
    }

    fn catch_up(&mut self) -> Result<(), Broken> {
        let before = self.screens().clone();
        self.d.server().catch_up();
        self.nothing_went_dark("late", &before)
    }

    /// Lets `time` pass, with everything the daemon does in it.
    fn run(&mut self, time: Duration) -> Result<(), Broken> {
        let end = self.now() + time;
        if self.asleep {
            // The clock of the daemon stands still in the meantime, except on Windows.
            if self.setup.server == Server::Native {
                self.d.server().pause(time);
            }
            return Ok(());
        }
        loop {
            let late = self.d.ctrl.backend().pending.as_ref().map(|(due, _)| *due);
            if late.is_some_and(|due| due <= self.now()) {
                self.catch_up()?;
            }
            if self.setup.server != Server::Wayland && *self.screens() != self.reported {
                self.reported = self.screens().clone();
                self.event_at = Some(self.now() + Duration::from_millis(150));
            }
            let timers = [
                late,
                self.event_at,
                self.reconcile.front().copied(),
                Some(self.next_poll),
                Some(self.next_housekeeping),
                Some(end),
            ];
            let next = timers.into_iter().flatten().min().unwrap();
            if next > self.now() {
                let wait = next - self.now();
                self.d.server().pause(wait);
            }
            let now = self.now();
            if self.event_at.is_some_and(|at| at <= now) {
                self.event_at = None;
                self.reported = self.screens().clone();
                self.act("event", |c, _| c.on_event())?;
            } else if self.reconcile.front().is_some_and(|at| *at <= now) {
                self.reconcile.pop_front();
                let _ = self.act("resume", |c, _| c.on_wake_resume(true))?;
            } else if self.next_poll <= now {
                self.next_poll = now + Duration::from_millis(500);
                let mut processes = self.processes();
                let changed = self.act("poll", |c, now| c.poll_triggers(&mut processes, now))?;
                if !matches!(changed, Ok(false)) {
                    self.blur();
                }
            } else if self.next_housekeeping <= now {
                self.next_housekeeping = now + Duration::from_secs(2);
                self.housekeeping()?;
            } else if now >= end {
                return Ok(());
            }
        }
    }

    fn housekeeping(&mut self) -> Result<(), Broken> {
        let mut processes = self.processes();
        let _ = self.act("retry", |c, now| {
            c.retry_startup_if_needed(&mut processes, now)
        })?;
        match self.setup.server {
            Server::X11 => {}
            Server::Native | Server::Wayland => {
                let _ = self.act("look", |c, _| c.notice_layout_change())?;
            }
        }
        let _ = self.act("repaint", |c, _| c.check_artwork_reload(false))?;
        Ok(())
    }

    /// Lets the timers run until nothing changes any more.
    fn rest(&mut self) -> Result<(), Broken> {
        if self.asleep {
            self.step(Step::WakeUp(false))?;
        }
        self.run(Duration::from_secs(3))?;
        let server = self.d.server();
        (server.fail_next, server.disturb_next, server.ignore_next) = (0, 0, 0);
        (server.fail_queries, server.lag_next) = (0, None);

        let mut quiet = 0;
        for _ in 0..60 {
            let before = (self.d.server().attempts, self.screens().clone());
            self.run(Duration::from_secs(10))?;
            if before == (self.d.server().attempts, self.screens().clone()) {
                quiet += 1;
            } else {
                quiet = 0;
            }
            // What failed is tried again after a minute at the latest. Automation waits that long as
            // well after the main monitor was missing, even if it is back sooner.
            let status = self.d.ctrl.status(self.now());
            let failed = status.poster_error.is_some() || self.trouble;
            let waits = failed || status.mode != self.expected_mode();
            if quiet >= if waits { 7 } else { 1 } {
                return self.check();
            }
        }
        Err("does not come to rest: the layout still changes after ten minutes".into())
    }

    // --- What the user and the desktop do --------------------------------------------------------------

    /// The user is content with the layout as it is.
    fn adopt(&mut self) {
        let screens = self.screens().clone();
        for o in screens.outputs.iter().filter(|o| o.connected) {
            let place = o.geometry.zip(o.current_mode.clone());
            let on = Some(place.is_some());
            let wish = Wish { on, place };
            self.wishes.outputs.insert(o.name.clone(), wish);
        }
        self.wishes.mirrored = overlaps(&screens);
        self.wishes.may_stay = false;
        self.before_game = None;
        if self.setup.marked == Marked::Flag {
            let is_seen =
                |name: &String| !self.setup.hides_unplugged || is_connected(&screens, name);
            self.flag = flagged(&screens).filter(is_seen);
            let still_closed = |name: &String| {
                self.flag.as_ref() == Some(name) && screens.active_geometry(name).is_none()
            };
            self.closed_panel = self.closed_panel.take().filter(still_closed);
        }
    }

    /// Nobody can tell where Perdeon should put the outputs back to, only which ones are on.
    fn forget_places(&mut self) {
        for wish in self.wishes.outputs.values_mut() {
            wish.place = None;
        }
        self.before_game = None;
    }

    /// Whether the daemon has not seen the last change yet, or takes the next one for the desktop's.
    fn is_ambiguous(&self) -> bool {
        self.now() < self.busy_until || self.trouble || self.unseen.is_some()
    }

    /// The user has arranged `names` in the display settings.
    fn arranged(&mut self, names: &[&str], before: &ScreenTopology, ambiguous: bool) {
        self.unsure_of_control |= self.unseen.is_some();
        self.remember();
        for name in names {
            let is_on = self.area(name).is_some();
            if is_on != before.active_geometry(name).is_some() {
                // The daemon cannot see that it was off or on in between, or whether it was its own
                // request that has switched the output on.
                let is_clear = !is_on && self.seen.0.active_geometry(name).is_some();
                let on = (is_clear || !ambiguous).then_some(is_on);
                self.wishes.outputs.get_mut(*name).unwrap().on = on;
            }
            if is_on {
                self.user_off.remove(*name);
            } else {
                self.user_off.insert(name.to_string());
            }
        }
        let mirrored = overlaps(self.screens());
        if ambiguous {
            // It counts as the desktop's doing, or as the user's. Then the user is content with the rest
            // as it is as well.
            self.forget_what_was_on();
            self.wishes.mirrored.extend(mirrored);
            self.forget_places();
            self.mirror_changed = true;
            self.unsure_of_control = true;
            self.wishes.may_stay = true;
        } else if self.d.ctrl.effective_mode() == EffectiveMode::Poster {
            self.adopt();
        } else if self.nothing_is_mirrored("").is_ok()
            && !overlaps(before).is_empty()
            && on(before)
                .map(|o| &o.name)
                .eq(on(self.screens()).map(|o| &o.name))
            && !self.posters().is_empty()
            && !self.working_outputs().is_empty()
        {
            self.adopt();
            // A mirror that was about to end anyway ends either way.
            self.unsure_of_control |= self.expected_mode() == EffectiveMode::Poster;
            self.control = ControlMode::ManualPoster;
        } else {
            self.mirror_changed = true;
            if mirrored.is_empty() && !overlaps(before).is_empty() {
                // An end of the mirror as well, if the outputs that are on are all for the poster.
                self.unsure_of_control = true;
                self.wishes.may_stay = true;
                self.forget_what_was_on();
            }
            self.wishes.mirrored.extend(mirrored);
            self.forget_places();
        }
    }

    /// The outputs may stay on or off as they are, or go back to what the user had before.
    fn forget_what_was_on(&mut self) {
        let screens = self.screens().clone();
        for (name, wish) in &mut self.wishes.outputs {
            if wish.on != Some(screens.active_geometry(name).is_some()) {
                wish.on = None;
            }
        }
    }

    /// Whether Perdeon has changed nothing the user would get back on quit.
    fn is_as_wished(&self) -> bool {
        self.screens().outputs.iter().all(|o| {
            let place = o.geometry.zip(o.current_mode.clone());
            !o.connected || self.wishes.outputs[&o.name].place == place
        })
    }

    fn step(&mut self, step: Step) -> Result<(), Broken> {
        let external = !matches!(step, Step::WakeUp(_) | Step::Sleep);
        if self.asleep && external && !matches!(step, Step::Plug(..) | Step::Unplug(..)) {
            return Ok(());
        }
        let marked = self.setup.marked;
        let ambiguous = self.is_ambiguous() || self.d.server().pending.is_some();
        match step {
            Step::Unplug(..)
            | Step::Plug(..)
            | Step::SwitchOff(_)
            | Step::SwitchOn(..)
            | Step::Move(..)
            | Step::Extend
            | Step::MakePrimary(_)
            | Step::ToggleResolution(_) => self.catch_up()?,
            _ => {}
        }
        let name = |i: usize| self.names[i.min(self.names.len() - 1)];
        match step {
            Step::Unplug(i, leaves) => {
                let name = name(i);
                if !self.d.server().out(name).connected {
                    return Ok(());
                }
                self.before_hotplug();
                self.user_off.remove(name);
                self.gone_unseen.insert(name.into());
                let fake = self.d.server();
                fake.out(name).connected = false;
                if leaves != Leaves::Running {
                    fake.switch_off(name);
                }
                if fake.hides_unplugged && self.flag.as_deref() == Some(name) {
                    self.flag = None; // nobody can see that it is marked
                }
                if leaves == Leaves::OthersMoveUp {
                    tidy(fake);
                    if fake.out(name).is_primary && marked == Marked::Flag {
                        let heir = on(&fake.topology).next().map(|o| o.name.clone());
                        if let Some(heir) = heir {
                            set_flag(fake, Some(&heir), marked);
                            // The user has never marked it. If it is for the poster, the flag may
                            // as well go to the output they work on.
                            self.flag = Some(heir);
                            self.flag = self.flagged_main();
                            self.has_heir = true;
                            self.follow_flag();
                        }
                    }
                }
                self.hotplugged();
            }
            Step::Plug(i, spot) => {
                let name = name(i);
                if self.d.server().out(name).connected {
                    return Ok(());
                }
                self.before_hotplug();
                if std::mem::take(&mut self.has_heir) {
                    // The main monitor may be the one that is back, or the one that was marked.
                    self.main = self.main.take().filter(|_| self.setup.primary_named);
                    self.flag = None;
                }
                let fake = self.d.server();
                fake.out(name).connected = true;
                if let Some(spot) = spot {
                    fake.switch_off(name);
                    place(fake, name, spot, marked);
                }
                let is_on = self.area(name).is_some();
                self.opened(name);
                let is_seen_gone = !self.gone_unseen.contains(name);
                if !is_seen_gone {
                    // To the daemon it has been there all the time and was switched off or moved.
                    self.mirror_changed = true;
                    self.forget_what_was_on();
                    self.forget_places();
                    self.wishes.may_stay = true;
                    if !is_on {
                        self.user_off.insert(name.into());
                    }
                }
                let mirrored = overlaps(self.screens());
                self.wishes.mirrored.extend(mirrored);
                let wish = self.wishes.outputs.get_mut(name).unwrap();
                // Perdeon switches it on for the poster. If it was on before in a place of its own, it
                // stays on.
                let had_a_place = wish.on == Some(true) && wish.place.is_some();
                wish.on = if (is_on || had_a_place) && is_seen_gone {
                    Some(true)
                } else {
                    None
                };
                self.hotplugged();
            }
            Step::SwitchOff(i) => {
                let name = name(i);
                if self.area(name).is_none() || on(self.screens()).count() < 2 {
                    return Ok(());
                }
                let before = self.screens().clone();
                self.d.server().switch_off(name);
                self.mark_by_position();
                self.arranged(&[name], &before, ambiguous);
            }
            Step::SwitchOn(i, spot) => {
                let name = name(i);
                if !self.d.server().out(name).connected || self.area(name).is_some() {
                    return Ok(());
                }
                let before = self.screens().clone();
                place(self.d.server(), name, spot, marked);
                let closed_panel = self.closed_panel.clone();
                self.arranged(&[name], &before, ambiguous);
                if self.main.as_deref() == Some(name) {
                    // What came while the main monitor was off gets its place only now.
                    self.forget_places();
                }
                if closed_panel.as_deref() == Some(name) {
                    self.closed_panel = closed_panel;
                    self.opened(name);
                }
            }
            Step::Move(i, spot) => {
                let name = name(i);
                if self.area(name).is_none() || on(self.screens()).count() < 2 {
                    return Ok(());
                }
                let before = self.screens().clone();
                place(self.d.server(), name, spot, marked);
                if self.differs(&before, self.screens()) {
                    self.arranged(&[name], &before, ambiguous);
                }
            }
            Step::Extend => {
                let before = self.screens().clone();
                extend(self.d.server(), marked);
                if self.differs(&before, self.screens()) {
                    let names = self.names.clone();
                    let names: Vec<_> = names
                        .into_iter()
                        .filter(|n| self.area(n).is_some())
                        .collect();
                    self.arranged(&names, &before, ambiguous);
                }
            }
            Step::MakePrimary(i) => {
                let name = name(i);
                if marked != Marked::Flag || self.area(name).is_none() {
                    return Ok(());
                }
                // Display servers mark any or all of the outputs that share a picture.
                // While Perdeon mirrors them, the main monitor stays the one from before.
                let shares = |pair: &(String, String)| pair.0 == name || pair.1 == name;
                if self.d.ctrl.effective_mode() == EffectiveMode::Mirror
                    || overlaps(self.screens()).iter().any(shares)
                {
                    return Ok(());
                }
                if self.d.server().out(name).is_primary {
                    return Ok(());
                }
                let before = self.screens().clone();
                set_flag(self.d.server(), Some(name), marked);
                self.arranged(&[name], &before, ambiguous);
                self.flag = Some(name.into());
                self.has_heir = false;
                self.follow_flag();
            }
            Step::ToggleResolution(i) => {
                let name = name(i);
                if self.area(name).is_none() {
                    return Ok(());
                }
                let as_wished = self.is_as_wished();
                let before = self.screens().clone();
                toggle_resolution(self.d.server(), name, marked);
                let started = (self.wishes.clone(), before.outputs.clone());
                let ended = self.before_game.take();
                self.arranged(&[], &before, ambiguous || !as_wished);
                if !as_wished {
                    self.wishes.may_stay = true;
                    self.forget_what_was_on();
                }
                // If that makes outputs overlap, or ends that, it does count as an arrangement.
                let is_game = overlaps(&before) == overlaps(self.screens());
                self.before_game = match ended {
                    Some((wishes, before)) if before == self.screens().outputs => {
                        self.wishes = wishes;
                        None
                    }
                    None if !ambiguous && !as_wished && is_game => Some(started),
                    _ => None,
                };
            }
            Step::Ask(mode) => self.ask(mode)?,
            Step::Meeting(on) => self.meeting = on,
            Step::Session(on) => {
                self.session = on;
                self.unsure_of_control |= self.unseen.is_some();
                self.blur();
                self.forget_late_mirror();
                let _ = self.act("session", |c, now| {
                    if on {
                        c.session_started(now)
                    } else {
                        c.session_ended(now)
                    }
                })?;
            }
            Step::Lock if self.setup.server == Server::Native => {
                self.locked = true;
                self.act("lock", |c, _| c.on_screen_locked())?;
            }
            Step::Lock => {}
            Step::Unlock if self.locked => {
                self.locked = false;
                let _ = self.act("unlock", |c, _| c.on_screen_unlocked())?;
            }
            Step::Unlock => {
                if self.setup.server != Server::Native && self.reconcile.is_empty() {
                    let soon = self.now() + Duration::from_millis(400);
                    self.reconcile.push_back(soon);
                }
            }
            Step::Sleep if !self.asleep => {
                // What the user did just before looks like the desktop getting ready for the sleep.
                self.unsure_of_control |= self.unseen.is_some();
                self.blur();
                // Linux is only told to delay the sleep if there is something to do before it.
                if self.setup.server == Server::Native || self.setup.poster_on_sleep {
                    let _ = self.act("sleep", |c, _| c.on_prepare_for_sleep())?;
                    if self.setup.poster_on_sleep && self.control == ControlMode::ManualMirror {
                        self.control = ControlMode::Auto;
                    }
                }
                self.asleep = true;
            }
            Step::Sleep => {}
            Step::WakeUp(extended) if self.asleep => {
                self.asleep = false;
                if extended && self.d.ctrl.effective_mode() == EffectiveMode::Mirror {
                    extend(self.d.server(), marked);
                }
                self.busy_until = self.now() + DESKTOP_IS_BUSY;
                let now = self.now();
                (self.next_poll, self.next_housekeeping) = (now, now);
                self.act("resumed", |c, _| c.on_resumed())?;
                self.reconcile = match self.setup.server {
                    Server::Native => VecDeque::from([now]),
                    _ => [500, 2000, 4500]
                        .map(|ms| now + Duration::from_millis(ms))
                        .into(),
                };
            }
            Step::WakeUp(_) => {}
            Step::Refuse(n) => {
                self.trouble = true;
                self.d.server().fail_next = n;
            }
            Step::Disturb(n) => {
                self.trouble = true;
                self.d.server().disturb_next = n;
            }
            Step::Ignore(n) => {
                self.trouble = true;
                self.d.server().ignore_next = n;
            }
            Step::Delay(ms) => {
                self.trouble |= ms >= 1000;
                self.d.server().lag_next = Some(Duration::from_millis(ms));
            }
            Step::Silence(n) => self.d.server().fail_queries = n,
            Step::CrashAndRestart => {
                self.blur();
                if self.d.ctrl.effective_mode() == EffectiveMode::Mirror {
                    // What the user has done to the mirror just now is not on record.
                    for name in self.user_off.difference(&self.seen.1) {
                        self.wishes.outputs.get_mut(name).unwrap().on = None;
                    }
                }
                if ambiguous {
                    self.forget_places();
                }
                if self.differs(&self.seen.0, self.screens()) {
                    // Whoever has changed the layout since the last look, it counts as the user's.
                    self.forget_what_was_on();
                    self.wishes.may_stay = true;
                }
                let before = overlaps(self.screens());
                self.catch_up()?;
                // A mirror that is only shown after its daemon died is taken for the user's.
                let after = overlaps(self.screens());
                let late: Vec<_> = after.difference(&before).cloned().collect();
                if !late.is_empty() {
                    self.forget_what_was_on();
                    self.wishes.may_stay = true;
                }
                self.wishes.mirrored.extend(late);
                self.blind = true;
                let config = self.config.clone();
                let spare = Daemon::prepare(Fake::pair(), "");
                self.d = std::mem::replace(&mut self.d, spare).crash_and_restart(&config);
                self.control = ControlMode::Auto;
                (self.session, self.locked) = (false, false);
                self.event_at = None;
                self.reconcile.clear();
                self.start()?;
            }
        }
        Ok(())
    }

    /// The marked output is on again after it was off when Perdeon started.
    fn opened(&mut self, name: &str) {
        if self.d.ctrl.effective_mode() == EffectiveMode::Mirror {
            return; // while Perdeon mirrors, the main monitor stays the one from before
        }
        let is_marked = flagged(self.screens()).as_deref() == Some(name);
        if is_marked && self.closed_panel.as_deref() == Some(name) && self.area(name).is_some() {
            self.flag = Some(name.into());
            self.follow_flag();
        }
    }

    fn follow_flag(&mut self) {
        self.closed_panel = None;
        if !self.setup.primary_named {
            self.main = self.flagged_main();
        }
    }

    fn mark_by_position(&mut self) {
        let marked = self.setup.marked;
        if marked == Marked::ByPosition {
            set_flag(self.d.server(), None, marked);
        }
    }

    /// Two things happened between two looks of the daemon. It cannot tell them apart, so what the
    /// user did first may be taken for a part of the second.
    fn blur(&mut self) {
        if let Some(before) = self.unseen.clone() {
            self.or_as_well(&before.wishes);
        }
    }

    /// Keeps what the user wanted before the first thing they do behind the back of the daemon.
    fn remember(&mut self) {
        let marked = || {
            (
                self.main.clone(),
                self.flag.clone(),
                self.closed_panel.clone(),
            )
        };
        self.unseen.get_or_insert_with(|| Intent {
            wishes: self.wishes.clone(),
            marked: marked(),
        });
    }

    /// Either these wishes or the present ones may come true.
    fn or_as_well(&mut self, other: &Wishes) {
        self.wishes.mirrored.extend(other.mirrored.iter().cloned());
        for (name, wish) in &mut self.wishes.outputs {
            if wish.on != other.outputs[name].on {
                wish.on = None;
            }
        }
        self.wishes.may_stay = true;
        self.forget_places();
    }

    fn before_hotplug(&mut self) {
        self.unsure_of_control |= self.unseen.is_some();
        self.blur();
        self.remember();
    }

    fn hotplugged(&mut self) {
        self.forget_places();
        self.busy_until = self.now() + DESKTOP_IS_BUSY;
        self.mark_by_position();
    }

    /// A request and whether the answer is true.
    fn ask(&mut self, mode: RequestedMode) -> Result<(), Broken> {
        self.blur();
        self.forget_late_mirror();
        let queries = self.d.server().fail_queries;
        let (result, shown) = self.act("request", |c, _| {
            (c.set_mode(mode), c.poster_request_result())
        })?;
        self.control = self.d.ctrl.control_mode();
        if let Err(err) = result {
            // The daemon may still find out that the user has ended the mirror just before.
            self.unsure_of_control |= self.unseen.is_some();
            let excused = self.trouble || queries > 0 || self.is_headless();
            return if excused {
                Ok(())
            } else {
                Err(format!("refused without a reason: {mode:?}: {err}"))
            };
        }
        self.mirror_changed = false;
        let is_armed = {
            let s = self.d.server();
            s.fail_next + s.disturb_next + s.ignore_next > 0 || s.lag_next.is_some()
        };
        if !is_armed && self.d.server().pending.is_none() {
            self.trouble = false;
        }
        // One output that does not come on is no failure of the request. The status names it.
        let is_complete = self.d.ctrl.status(self.now()).poster_error.is_none();
        match self.d.ctrl.effective_mode() {
            EffectiveMode::Mirror if !is_complete => Ok(()),
            EffectiveMode::Mirror => self.check_mirror("answered with success, but"),
            EffectiveMode::Poster => {
                self.nothing_is_mirrored("answered with success, but")?;
                // Whoever asks for something else can see in the status what is missing.
                if shown.is_ok() && mode == RequestedMode::Poster && is_complete {
                    self.check_posters("answered with success, but")?;
                }
                Ok(())
            }
        }
    }

    // --- What has to be true ----------------------------------------------------------------------------

    /// There is no main monitor to go by.
    fn is_headless(&self) -> bool {
        let connected = |o: &&OutputInfo| o.connected;
        let mut outputs = self.screens().outputs.iter().filter(connected);
        if self.setup.primary_named {
            !outputs.any(|o| o.name == self.names[MAIN])
        } else {
            outputs.next().is_none()
        }
    }

    /// The outputs the user works on. Everything else is there for the poster.
    fn working_outputs(&self) -> Vec<String> {
        let mut working: Vec<String> = Vec::new();
        let status = self.d.ctrl.status(self.now());
        let primary = self.main.clone().filter(|m| self.area(m).is_some());
        // While the main monitor is off, another one stands in for it. Which one is up to Perdeon.
        let stand_in = || status.primary.as_ref().map(|p| p.name.clone());
        working.extend(primary.or_else(stand_in));
        if self.setup.tv_named {
            let others = self.names.iter().filter(|n| **n != "HDMI-1");
            working.extend(others.map(|n| n.to_string()));
        }
        working.retain(|n| self.area(n).is_some());
        working
    }

    fn posters(&self) -> Vec<&OutputInfo> {
        let working = self.working_outputs();
        on(self.screens())
            .filter(|o| !working.contains(&o.name))
            .collect()
    }

    fn shows_working_area(&self, area: Rect) -> bool {
        let working = self.working_outputs();
        let mut areas = working.iter().filter_map(|n| self.area(n));
        areas.any(|w| w.overlaps(area))
    }

    /// Every connected output that is not to be found anywhere, although nobody switched it off.
    fn forgotten(&self) -> Option<&str> {
        let main_is_off = self.main.as_deref().is_some_and(|m| self.area(m).is_none())
            || on(self.screens()).next().is_none();
        let outputs = self.screens().outputs.iter();
        let mut off = outputs.filter(|o| {
            let is_poster = !self.setup.tv_named || o.name == "HDMI-1";
            o.connected && o.geometry.is_none() && is_poster && self.main.as_ref() != Some(&o.name)
        });
        // Nothing is placed around a main monitor that is off.
        off.find(|o| !self.user_off.contains(&o.name) && !main_is_off)
            .map(|o| o.name.as_str())
    }

    fn expected_mode(&self) -> EffectiveMode {
        let mirror = match self.control {
            ControlMode::ManualMirror => true,
            ControlMode::ManualPoster => false,
            ControlMode::Auto => self.meeting || self.session,
        };
        if mirror {
            EffectiveMode::Mirror
        } else {
            EffectiveMode::Poster
        }
    }

    fn check(&mut self) -> Result<(), Broken> {
        let status = self.d.ctrl.status(self.now());
        let is_on = |name: &Option<String>| name.as_deref().is_some_and(|n| self.area(n).is_some());
        let taken_for_main = status.primary.as_ref().map(|p| p.name.clone());
        // Mirrored outputs show the same picture, and display servers mark any of them.
        let same_picture = |a: &Option<String>, b: &Option<String>| {
            let area = |name: &Option<String>| name.as_deref().and_then(|n| self.area(n));
            area(a).zip(area(b)).is_some_and(|(a, b)| a.overlaps(b))
        };
        if is_on(&self.main) && !same_picture(&taken_for_main, &self.main) {
            return Err(format!(
                "wrong main monitor: {taken_for_main:?} instead of {:?}",
                self.main
            ));
        }
        // Perdeon marks the output it takes for the main one, if the config says which one that is.
        let is_named = self.setup.primary_named || self.main != self.flag;
        if self.setup.marked == Marked::Flag && is_on(&self.flag) && !is_named {
            let flagged = flagged(self.screens());
            if !same_picture(&flagged, &self.flag) {
                return Err(format!("primary flag moved: it is on {flagged:?}"));
            }
        }
        if std::mem::take(&mut self.unsure_of_control) {
            self.control = self.d.ctrl.control_mode();
        }
        if !self.trouble && !self.is_headless() {
            if self.d.ctrl.control_mode() != self.control {
                return Err(format!(
                    "wrong control: {:?} instead of {:?}",
                    self.d.ctrl.control_mode(),
                    self.control
                ));
            }
            if status.mode != self.expected_mode() && !self.locked {
                return Err(format!("wrong mode: {:?}", status.mode));
            }
        }
        let error = status.poster_error;
        match status.mode {
            EffectiveMode::Mirror => {
                if error.is_none() && !self.mirror_changed {
                    self.check_mirror("status says mirror, but")?;
                }
                Ok(())
            }
            EffectiveMode::Poster => {
                self.check_curtains()?;
                if error.is_none() {
                    self.check_posters("status shows no problem, but")?;
                }
                Ok(())
            }
        }
    }

    fn check_mirror(&self, claim: &str) -> Result<(), Broken> {
        let fake = self.d.ctrl.backend();
        if !fake.curtains.is_empty() || fake.jail.is_some() {
            return Err(format!("{claim} there is a poster in mirror mode: "));
        }
        if self.is_headless() || self.d.ctrl.backend().pending.is_some() {
            return Ok(());
        }
        let posters = self.posters();
        // Without a main monitor the others show the same picture.
        let picture = posters.first().and_then(|o| o.geometry);
        let is_in = |area: Rect| match self.working_outputs().is_empty() {
            true => picture.is_some_and(|p| p.overlaps(area)),
            false => self.shows_working_area(area),
        };
        let apart = posters.iter().find(|o| !is_in(o.geometry.unwrap()));
        if let Some(apart) = apart {
            return Err(format!("{claim} an output is not mirrored: {}", apart.name));
        }
        match self.forgotten() {
            Some(off) => Err(format!("{claim} an output is off: {off}")),
            None => Ok(()),
        }
    }

    fn nothing_is_mirrored(&self, claim: &str) -> Result<(), Broken> {
        let mirrored = self
            .posters()
            .into_iter()
            .find(|o| self.shows_working_area(o.geometry.unwrap()));
        match mirrored {
            Some(o) => Err(format!("{claim} an output is mirrored: {}", o.name)),
            None => Ok(()),
        }
    }

    /// Every poster output is covered, or the user can see why not.
    fn check_posters(&self, claim: &str) -> Result<(), Broken> {
        let covered = self.d.ctrl.backend().covered();
        // A closed laptop with only poster outputs: somebody has to look at one of them.
        if self.working_outputs().is_empty() {
            return match self.posters().is_empty() || claim.starts_with("status") {
                true => Ok(()),
                false => Err(format!(
                    "{claim} nothing is covered: the main monitor is off"
                )),
            };
        }
        for o in self.posters() {
            // The user has mirrored it, which `status` shows by its place.
            let mirrored = self.shows_working_area(o.geometry.unwrap());
            if !mirrored && !covered.contains(&o.name.as_str()) {
                return Err(format!("{claim} a poster output is bare: {}", o.name));
            }
        }
        match self.forgotten() {
            Some(off) => Err(format!("{claim} an output is off: {off}")),
            None => Ok(()),
        }
    }

    fn check_curtains(&self) -> Result<(), Broken> {
        let fake = self.d.ctrl.backend();
        for (name, area) in &fake.curtains {
            if self.area(name) != Some(*area) {
                return Err(format!("curtain in the wrong place: {name}"));
            }
            if self.main.as_ref() == Some(name) {
                return Err(format!("main monitor covered: {name}"));
            }
            if self.shows_working_area(*area) {
                return Err(format!("main picture covered: {name}"));
            }
        }
        let covered = fake.covered();
        let free = |o: &&OutputInfo| !covered.contains(&o.name.as_str());
        if !covered.is_empty() && !on(self.screens()).any(|o| free(&o)) {
            return Err("everything covered: ".into());
        }
        let jail_ok = match fake.jail {
            None => covered.is_empty(),
            Some(jail) => {
                !covered.is_empty()
                    && on(self.screens()).any(|o| free(&o) && o.geometry == Some(jail))
            }
        };
        if !jail_ok {
            return Err(format!(
                "pointer confined to the wrong place: {:?}",
                fake.jail
            ));
        }
        Ok(())
    }

    /// A clean quit gives the user their layout back.
    fn quit(&mut self) -> Result<(), Broken> {
        if self.asleep {
            self.step(Step::WakeUp(false))?;
        }
        let before = self.screens().clone();
        let (unseen, blind) = (self.unseen.clone(), self.blind);
        self.has_seen(&before);
        if let Some(intent) = unseen.filter(|_| self.is_partly_mirrored(&before)) {
            // A quit undoes what is left of the mirror, whoever moved the other outputs just now.
            self.or_as_well(&intent.wishes);
        }
        let recorded = load_state(&self.d.state).ok().flatten();
        let armed = {
            let s = self.d.server();
            s.fail_next + s.disturb_next + s.ignore_next + s.fail_queries > 0
                || s.lag_next.is_some()
                || s.pending.is_some()
        };
        let restored = self.d.ctrl.shutdown();
        self.d.server().catch_up();
        let saved = load_state(&self.d.state).ok().flatten();
        let has_data =
            |s: &perdeon::state::PersistedState| s.original.is_some() || s.snapshot.is_some();
        let fake = self.d.ctrl.backend();
        if !fake.curtains.is_empty() || fake.jail.is_some() {
            return Err("poster left behind after quit: ".into());
        }
        if on(&before).next().is_some() && on(self.screens()).next().is_none() {
            return Err("everything off after quit: ".into());
        }
        if blind {
            // It has touched nothing. The next start recovers from the crash.
            let kept = saved.is_some_and(|s| has_data(&s));
            if *self.screens() != before || kept != recorded.is_some_and(|s| has_data(&s)) {
                return Err("changed without a look: at quit".into());
            }
            return Ok(());
        }
        if !restored {
            // Not possible if nothing would be on then.
            let mut connected = self.screens().outputs.iter().filter(|o| o.connected);
            let possible = connected.any(|o| self.wishes.outputs[&o.name].on == Some(true));
            if !armed && !self.is_headless() && possible {
                return Err("quit could not restore the layout: although nothing failed".into());
            }
            if recorded.as_ref().is_some_and(has_data) && !saved.is_some_and(|s| has_data(&s)) {
                return Err("recovery data lost after a quit that failed: ".into());
            }
            return Ok(());
        }
        // Without a look at the layout it has not touched the file either.
        if saved.is_some_and(|s| has_data(&s)) {
            return Err("quit left recovery data behind: ".into());
        }
        if armed {
            return Ok(()); // accepted, and shown later or never
        }
        let screens = self.screens();
        if let Some(pair) = overlaps(screens).difference(&self.wishes.mirrored).next() {
            return Err(format!("mirrored after quit: {} and {}", pair.0, pair.1));
        }
        // Without any output of the original layout there is nothing to put the others back to. They
        // are side by side then, and the flag stays where it is.
        let original = recorded.and_then(|s| s.original);
        let nothing_left = original.is_some_and(|original| {
            let mut outputs = original.layout.outputs.iter();
            !outputs.any(|o| is_connected(screens, &o.name) && !self.user_off.contains(&o.name))
        });
        for o in screens
            .outputs
            .iter()
            .filter(|o| o.connected && !nothing_left)
        {
            let wish = &self.wishes.outputs[&o.name];
            let was_on = before.active_geometry(&o.name).is_some();
            if wish.on == Some(true) && was_on && o.geometry.is_none() {
                return Err(format!("off after quit: {}", o.name));
            }
            // Something stays on, whatever it was before.
            let mut wanted = on(screens).map(|o| self.wishes.outputs[&o.name].on);
            let is_unwanted = wish.on == Some(false) && o.geometry.is_some();
            if is_unwanted && wanted.any(|on| on == Some(true)) {
                return Err(format!("on after quit: {}", o.name));
            }
            if let Some((area, mode)) = &wish.place {
                let same = o.current_mode.as_ref().is_some_and(|m| same_mode(m, mode));
                if o.geometry != Some(*area) || !same {
                    return Err(format!("moved after quit: {} was at {area}", o.name));
                }
            }
        }
        if self.setup.marked == Marked::Flag && !self.wishes.may_stay && !nothing_left {
            let flagged = flagged(screens);
            let wanted = self.closed_panel.clone().or(self.flag.clone());
            // While it is off somebody else may have to take over, except from a closed panel.
            let is_there = |name: &String| match self.closed_panel.is_some() {
                true => is_connected(screens, name),
                false => self.area(name).is_some(),
            };
            if wanted.as_ref().is_some_and(is_there) && flagged != wanted {
                let wrong = format!("it is on {flagged:?} instead of {wanted:?}");
                return Err(format!("primary flag lost after quit: {wrong}"));
            }
        }
        if self.setup.marked == Marked::Nobody && screens.outputs.iter().any(|o| o.is_primary) {
            return Err("primary flag set after quit: there was none".into());
        }
        Ok(())
    }
}

/// What the daemon calls when the display server reports a change.
trait OnEvent {
    fn on_event(&mut self);
}

impl OnEvent for ModeController<Fake> {
    fn on_event(&mut self) {
        let _ = if self.backend().negative_origin {
            self.notice_layout_change().map(|_| ())
        } else {
            self.on_topology_changed()
        };
    }
}

// --- What people do in the display settings -----------------------------------------------------------

fn set_flag(fake: &mut Fake, name: Option<&str>, marked: Marked) {
    let by_position = on(&fake.topology)
        .find(|o| o.geometry.is_some_and(|g| (g.x, g.y) == (0, 0)))
        .or(on(&fake.topology).next())
        .map(|o| o.name.clone());
    let name = match marked {
        Marked::Flag => name.map(str::to_string),
        Marked::Nobody => None,
        Marked::ByPosition => by_position,
    };
    for o in &mut fake.topology.outputs {
        o.is_primary = Some(&o.name) == name.as_ref();
    }
}

/// The top left corner of the layout is the origin, on Windows and macOS that of the primary output.
fn tidy(fake: &mut Fake) {
    let areas: Vec<Rect> = on(&fake.topology).filter_map(|o| o.geometry).collect();
    let flagged = on(&fake.topology).find(|o| o.is_primary);
    let (left, top) = match flagged.and_then(|o| o.geometry) {
        Some(primary) if fake.negative_origin => (primary.x, primary.y),
        _ => (
            areas.iter().map(|r| r.x).min().unwrap_or(0),
            areas.iter().map(|r| r.y).min().unwrap_or(0),
        ),
    };
    let outputs = fake.topology.outputs.iter_mut().filter(|o| o.connected);
    for area in outputs.filter_map(|o| o.geometry.as_mut()) {
        area.x -= left;
        area.y -= top;
    }
    fake.fit_screen();
}

fn place(fake: &mut Fake, name: &str, spot: Spot, marked: Marked) {
    let running = fake.out(name).current_mode.clone();
    let others: Vec<OutputInfo> = on(&fake.topology)
        .filter(|o| o.name != name)
        .cloned()
        .collect();
    let areas = || others.iter().filter_map(|o| o.geometry);
    let out = fake.out(name);
    let at_index = |mode: &ModeInfo| out.available_modes.iter().position(|m| m.id == mode.id);
    let mut mode = running.as_ref().and_then(at_index).unwrap_or(0);
    let size = &out.available_modes[mode];
    let at = match spot {
        _ if others.is_empty() => (0, 0),
        Spot::Right => (areas().map(|r| r.right()).max().unwrap() as i16, 0),
        Spot::Left => {
            let left = areas().map(|r| r.x).min().unwrap();
            (left - size.width as i16, 0)
        }
        Spot::Below => (0, areas().map(|r| r.bottom()).max().unwrap() as i16),
        Spot::Mirrored => {
            let over = others[0].geometry.unwrap();
            let fits = |m: &ModeInfo| (m.width, m.height) == (over.width, over.height);
            mode = out.available_modes.iter().position(fits).unwrap_or(mode);
            (over.x, over.y)
        }
    };
    fake.arrange(name, mode, at);
    tidy(fake);
    if marked == Marked::ByPosition {
        set_flag(fake, None, marked);
    }
}

fn extend(fake: &mut Fake, marked: Marked) {
    let outputs: Vec<OutputInfo> = on(&fake.topology).cloned().collect();
    let mut x = 0;
    for o in outputs {
        let modes = &o.available_modes;
        let running = o.current_mode.as_ref().unwrap().id;
        let mode = modes.iter().position(|m| m.id == running).unwrap();
        fake.arrange(&o.name, mode, (x, 0));
        x += modes[mode].width as i16;
    }
    tidy(fake);
    if marked == Marked::ByPosition {
        set_flag(fake, None, marked);
    }
}

/// Neighbours to the right and below stay next to the output, like Windows does it.
fn toggle_resolution(fake: &mut Fake, name: &str, marked: Marked) {
    let out = fake.out(name);
    let was = out.geometry.unwrap();
    let first = out.current_mode.as_ref().unwrap().id == out.available_modes[0].id;
    fake.arrange(name, usize::from(first), (was.x, was.y));
    let now = fake.area(name).unwrap();
    for o in fake.topology.outputs.iter_mut().filter(|o| o.name != name) {
        if let Some(area) = o.geometry.as_mut() {
            if i32::from(area.x) >= was.right() {
                area.x += (now.right() - was.right()) as i16;
            }
            if i32::from(area.y) >= was.bottom() {
                area.y += (now.bottom() - was.bottom()) as i16;
            }
        }
    }
    tidy(fake);
    if marked == Marked::ByPosition {
        set_flag(fake, None, marked);
    }
}

// --- Running and shortening ---------------------------------------------------------------------------

fn play(case: &Case, mut log: Option<&mut String>) -> Result<(), Broken> {
    let mut note = |world: &World, what: &str| {
        if let Some(log) = &mut log {
            let status = world.d.ctrl.status(world.now());
            let _ = writeln!(
                log,
                "  {what}\n      {}\n      {:?} {:?}, main {:?}, covered {:?}, problem {:?}",
                describe(world.screens()),
                world.d.ctrl.effective_mode(),
                world.d.ctrl.control_mode(),
                status.primary.map(|p| p.name),
                world.d.ctrl.backend().covered(),
                status.poster_error,
            );
        }
    };
    let mut world = World::new(&case.setup)?;
    note(&world, "start");
    world.rest()?;
    for (step, then) in &case.steps {
        let result = world.step(*step);
        note(&world, &format!("{step:?}"));
        result?;
        let result = match then {
            Then::Millis(ms) => world.run(Duration::from_millis(*ms)),
            Then::Rest => world.rest(),
        };
        note(&world, &format!("  .. {then:?}"));
        result?;
    }
    let result = world.quit();
    note(&world, "quit");
    result
}

/// The broken rule, if there is one. A panic of the controller is one as well.
fn verdict(case: &Case) -> Option<Broken> {
    match catch_unwind(AssertUnwindSafe(|| play(case, None))) {
        Ok(result) => result.err(),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()));
            Some(format!("panic: {}", text.unwrap_or_default()))
        }
    }
}

fn rule(broken: &str) -> &str {
    broken.split(':').next().unwrap()
}

/// The shortest case that still breaks the same rule.
fn shorten(mut case: Case, broken: &str) -> Case {
    loop {
        let simpler = case
            .simpler()
            .into_iter()
            .find(|simpler| verdict(simpler).is_some_and(|other| rule(&other) == rule(broken)));
        match simpler {
            Some(simpler) => case = simpler,
            None => return case,
        }
    }
}

fn report(seed: u64, broken: &str) -> String {
    let case = shorten(Case::random(seed), broken);
    let mut log = String::new();
    let result = catch_unwind(AssertUnwindSafe(|| play(&case, Some(&mut log))));
    let broken = match result {
        Ok(Err(broken)) => broken,
        _ => broken.to_string(),
    };
    let steps: String = case
        .steps
        .iter()
        .map(|(step, then)| format!("  {step:?}, then {then:?}\n"))
        .collect();
    format!(
        "seed {seed}: {broken}\n{:?}\n{steps}what happened:\n{log}\n",
        case.setup
    )
}

/// Plays all `seeds` on several threads and reports one case for every broken rule.
fn play_all(seeds: std::ops::Range<u64>) {
    if let Ok(seed) = std::env::var("PERDEON_MODEL_SEED") {
        let seed = seed.parse().expect("PERDEON_MODEL_SEED is a number");
        let broken = verdict(&Case::random(seed));
        println!("{}", report(seed, broken.as_deref().unwrap_or("in order")));
        assert!(broken.is_none(), "seed {seed}: {broken:?}");
        return;
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = AtomicU64::new(seeds.start);
    let failures: Mutex<BTreeMap<String, (u64, u64, Broken)>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= seeds.end {
                    return;
                }
                if let Some(broken) = verdict(&Case::random(seed)) {
                    eprintln!("seed {seed}: {broken}");
                    let mut failures = failures.lock().unwrap();
                    let entry = failures.entry(rule(&broken).to_string()).or_insert((
                        0,
                        seed,
                        broken.clone(),
                    ));
                    entry.0 += 1;
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    let mut text = String::new();
    for (count, seed, broken) in failures.values() {
        let _ = writeln!(text, "{count} x {}", report(*seed, broken));
    }
    assert!(failures.is_empty(), "\n{text}");
}

#[test]
fn whatever_happens_the_screens_stay_usable_and_the_layout_comes_back() {
    play_all(0..1500);
}

/// The same with many more seeds. Runs for minutes.
#[test]
#[ignore = "takes minutes"]
fn whatever_happens_in_a_long_run() {
    let runs = std::env::var("PERDEON_MODEL_RUNS").ok();
    let runs = runs.map_or(100_000, |n| {
        n.parse().expect("PERDEON_MODEL_RUNS is a number")
    });
    play_all(1_000_000..1_000_000 + runs);
}
