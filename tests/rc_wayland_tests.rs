//! Regression tests for defects found on real Wayland compositors before the first release candidate.
//!
//! The compositors are imitated here: a small server speaks the Wayland wire protocol, a socket
//! answers like Sway or Hyprland, and a script takes the place of `kscreen-doctor`. The live runs
//! against the real ones are in `scripts/qa-containers`.
#![cfg(target_os = "linux")]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use perdeon::config::{parse_hex_color, Config, PosterConfig};
use perdeon::core::backend::DisplayBackend;
use perdeon::core::capabilities::{
    build_capabilities_with_probe, CapabilityProbe, CapabilityState, DisplayServerKind,
};
use perdeon::core::layout::{plan_poster_layout_with_origin, resolve_roles};
use perdeon::core::types::{
    LayoutPlan, OutputPlan, Rect, RequestedMode, ScreenTopology, ROTATION_90_BIT,
};
use perdeon::modes::ModeController;
use perdeon::platform::wayland::compositors::{
    apply_kscreen_mirror, convert_mutter_state_to_topology, fetch_mutter_state,
    gnome_curtain_extension_version, has_gnome_curtain_extension, has_kscreen_doctor,
    has_mutter_display_config, is_outdated_curtain_extension, kscreen_doctor_can_mirror,
    kscreen_layout_args, parse_hyprland_monitors_json, parse_kscreen_json, parse_sway_outputs_json,
    plan_mutter_config, send_hyprland_rules, GnomeCurtainClient, HyprlandRule, MutterDisplayState,
    MutterLogicalMonitor, MutterModeInfo, MutterPhysicalMonitor, GNOME_CURTAIN_VERSION,
};
use perdeon::platform::wayland::protocol::LayerShellManager;
use perdeon::platform::wayland::{check_layout, WaylandBackend};
use perdeon::poster::{compose_poster, ArtworkSignature, ComposedPoster};
use perdeon::state::{load_state, PersistedState};
use perdeon::triggers::ProcessScanner;
use serde_json::{json, Value};
use tempfile::TempDir;
use zbus::message::Header;
use zbus::zvariant::OwnedValue;

// ---------------------------------------------------------------------------
// Environment: tests that change it run one after the other
// ---------------------------------------------------------------------------

static ENVIRONMENT: Mutex<()> = Mutex::new(());

struct Env {
    saved: Vec<(&'static str, Option<OsString>)>,
    _guard: MutexGuard<'static, ()>,
}

impl Env {
    /// Starts from a session without any compositor, whatever the machine running the tests offers.
    fn new(vars: &[(&'static str, &str)]) -> Self {
        let guard = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let mut env = Self {
            saved: Vec::new(),
            _guard: guard,
        };
        for name in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "SWAYSOCK",
            "HYPRLAND_INSTANCE_SIGNATURE",
            "XDG_CURRENT_DESKTOP",
        ] {
            env.set(name, None);
        }
        for (name, value) in vars {
            env.set(name, Some(value));
        }
        env
    }

    fn set(&mut self, name: &'static str, value: Option<&str>) {
        self.saved.push((name, std::env::var_os(name)));
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for (name, value) in self.saved.drain(..).rev() {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A compositor with wl_output, wl_shm and (optionally) zwlr_layer_shell_v1
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct MockOutput {
    global: u32,
    name: String,
    rect: Rect,
}

#[derive(Clone, Copy)]
enum Object {
    Registry,
    Compositor,
    Shm,
    ShmPool,
    LayerShell,
    Output(u32),
    Surface,
    LayerSurface { surface: u32, output: u32 },
    Buffer { width: u32, height: u32 },
}

struct MockClient {
    stream: UnixStream,
    objects: HashMap<u32, Object>,
    /// Buffer and its size attached to each surface since its last commit.
    attached: HashMap<u32, (u32, u32, u32)>,
    /// Layer surfaces that still wait for their first size, and for how many roundtrips.
    unconfigured: Vec<(u32, u32, MockOutput)>,
}

impl MockClient {
    fn send(&mut self, object: u32, opcode: u16, args: &[u8]) {
        let size = 8 + args.len() as u32;
        let mut message = object.to_ne_bytes().to_vec();
        message.extend_from_slice(&((size << 16) | u32::from(opcode)).to_ne_bytes());
        message.extend_from_slice(args);
        let _ = self.stream.write_all(&message);
    }

    fn send_words(&mut self, object: u32, opcode: u16, words: &[u32]) {
        let args: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        self.send(object, opcode, &args);
    }

    fn announce(&mut self, registry: u32, global: u32, interface: &str, version: u32) {
        let mut args = global.to_ne_bytes().to_vec();
        args.extend(wire_string(interface));
        args.extend_from_slice(&version.to_ne_bytes());
        self.send(registry, 0, &args);
    }

    fn describe_output(&mut self, object: u32, output: &MockOutput) {
        let (x, y) = (i32::from(output.rect.x), i32::from(output.rect.y));
        let mut geometry: Vec<u8> = [x, y, 500, 300, 0]
            .iter()
            .flat_map(|w| w.to_ne_bytes())
            .collect();
        geometry.extend(wire_string("mock"));
        geometry.extend(wire_string(&output.name));
        geometry.extend_from_slice(&0u32.to_ne_bytes());
        self.send(object, 0, &geometry);
        let (width, height) = (output.rect.width.into(), output.rect.height.into());
        self.send_words(object, 1, &[3, width, height, 60_000]);
        self.send(object, 4, &wire_string(&output.name));
        self.send_words(object, 2, &[]);
    }

    fn configure(&mut self, layer_surface: u32, output: &MockOutput) {
        let (width, height) = (output.rect.width.into(), output.rect.height.into());
        self.send_words(layer_surface, 0, &[1, width, height]);
    }
}

fn wire_string(text: &str) -> Vec<u8> {
    let mut out = (text.len() as u32 + 1).to_ne_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out.push(0);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

#[derive(Default)]
struct MockState {
    layer_shell: bool,
    outputs: Vec<MockOutput>,
    clients: Vec<MockClient>,
    /// Every committed buffer: output name, width, height.
    painted: Vec<(String, u32, u32)>,
    /// Hands a buffer back right after the commit, as compositors do that copy it to the GPU.
    releases_at_once: bool,
    /// Roundtrips it takes until a new layer surface learns its size.
    configures_after: u32,
}

struct MockCompositor {
    dir: TempDir,
    state: Arc<Mutex<MockState>>,
}

impl MockCompositor {
    const SOCKET: &'static str = "wayland-mock";

    fn start(layer_shell: bool, outputs: &[(&str, Rect)]) -> Self {
        let dir = TempDir::new().unwrap();
        let listener = UnixListener::bind(dir.path().join(Self::SOCKET)).unwrap();
        let state = Arc::new(Mutex::new(MockState {
            layer_shell,
            outputs: outputs
                .iter()
                .zip(10..)
                .map(|((name, rect), global)| MockOutput {
                    global,
                    name: name.to_string(),
                    rect: *rect,
                })
                .collect(),
            ..Default::default()
        }));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = Arc::clone(&shared);
                thread::spawn(move || serve(stream, &state));
            }
        });
        Self { dir, state }
    }

    fn env(&self, desktop: &str) -> Env {
        Env::new(&[
            ("XDG_RUNTIME_DIR", self.dir.path().to_str().unwrap()),
            ("WAYLAND_DISPLAY", Self::SOCKET),
            ("XDG_CURRENT_DESKTOP", desktop),
        ])
    }

    fn painted(&self) -> Vec<(String, u32, u32)> {
        self.state.lock().unwrap().painted.clone()
    }

    fn resize(&self, name: &str, width: u16, height: u16) {
        let mut state = self.state.lock().unwrap();
        let state = &mut *state;
        let output = state.outputs.iter_mut().find(|o| o.name == name).unwrap();
        (output.rect.width, output.rect.height) = (width, height);
        for client in &mut state.clients {
            for (id, object) in client.objects.clone() {
                match object {
                    Object::Output(global) if global == output.global => {
                        client.describe_output(id, output);
                    }
                    Object::LayerSurface { output: on, .. } if on == output.global => {
                        client.configure(id, output);
                    }
                    _ => {}
                }
            }
        }
    }

    fn unplug(&self, name: &str) {
        let mut state = self.state.lock().unwrap();
        let position = state.outputs.iter().position(|o| o.name == name).unwrap();
        let global = state.outputs.remove(position).global;
        for client in &mut state.clients {
            for (id, object) in client.objects.clone() {
                match object {
                    // zwlr_layer_surface_v1.closed
                    Object::LayerSurface { output, .. } if output == global => {
                        client.send_words(id, 1, &[]);
                    }
                    // wl_registry.global_remove
                    Object::Registry => client.send_words(id, 1, &[global]),
                    _ => {}
                }
            }
        }
    }

    fn plug(&self, name: &str, rect: Rect) {
        let mut state = self.state.lock().unwrap();
        let global = 100;
        state.outputs.push(MockOutput {
            global,
            name: name.into(),
            rect,
        });
        for client in &mut state.clients {
            for (id, object) in client.objects.clone() {
                if matches!(object, Object::Registry) {
                    client.announce(id, global, "wl_output", 4);
                }
            }
        }
    }

    fn die(&self) {
        for client in &self.state.lock().unwrap().clients {
            let _ = client.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Ends only the connections that draw curtains, as a protocol error does.
    fn drop_curtain_clients(&self) {
        for client in &self.state.lock().unwrap().clients {
            let draws = |o: &Object| matches!(o, Object::LayerShell);
            if client.objects.values().any(draws) {
                let _ = client.stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    /// Buffers that exist in the compositor, whatever they are used for.
    fn buffers(&self) -> usize {
        let state = self.state.lock().unwrap();
        let objects = state.clients.iter().flat_map(|c| c.objects.values());
        objects
            .filter(|o| matches!(o, Object::Buffer { .. }))
            .count()
    }
}

fn serve(mut stream: UnixStream, shared: &Mutex<MockState>) {
    let index = {
        let mut state = shared.lock().unwrap();
        state.clients.push(MockClient {
            stream: stream.try_clone().unwrap(),
            objects: HashMap::new(),
            attached: HashMap::new(),
            unconfigured: Vec::new(),
        });
        state.clients.len() - 1
    };
    loop {
        let mut header = [0u8; 8];
        if stream.read_exact(&mut header).is_err() {
            return;
        }
        let object = u32::from_ne_bytes(header[..4].try_into().unwrap());
        let size_opcode = u32::from_ne_bytes(header[4..].try_into().unwrap());
        let mut args = vec![0u8; (size_opcode >> 16) as usize - 8];
        if stream.read_exact(&mut args).is_err() {
            return;
        }
        let mut state = shared.lock().unwrap();
        handle(&mut state, index, object, size_opcode & 0xffff, &args);
    }
}

fn handle(state: &mut MockState, index: usize, id: u32, opcode: u32, args: &[u8]) {
    let word = |i: usize| u32::from_ne_bytes(args[i * 4..i * 4 + 4].try_into().unwrap());
    let client = &mut state.clients[index];
    if id == 1 && opcode == 0 {
        client.send_words(word(0), 0, &[1]); // wl_callback.done
        client.send_words(1, 1, &[word(0)]); // wl_display.delete_id
        for (layer, left, output) in std::mem::take(&mut client.unconfigured) {
            match left {
                1 => client.configure(layer, &output),
                _ => client.unconfigured.push((layer, left - 1, output)),
            }
        }
        return;
    }
    if id == 1 {
        let registry = word(0);
        client.objects.insert(registry, Object::Registry);
        client.announce(registry, 1, "wl_compositor", 4);
        client.announce(registry, 2, "wl_shm", 1);
        if state.layer_shell {
            client.announce(registry, 3, "zwlr_layer_shell_v1", 4);
        }
        for output in &state.outputs {
            client.announce(registry, output.global, "wl_output", 4);
        }
        return;
    }
    match (client.objects.get(&id).copied(), opcode) {
        (Some(Object::Registry), 0) => {
            let new_id = u32::from_ne_bytes(args[args.len() - 4..].try_into().unwrap());
            let object = match word(0) {
                1 => Object::Compositor,
                2 => Object::Shm,
                3 => Object::LayerShell,
                global => Object::Output(global),
            };
            client.objects.insert(new_id, object);
            if let Object::Output(global) = object {
                if let Some(output) = state.outputs.iter().find(|o| o.global == global) {
                    client.describe_output(new_id, output);
                }
            }
        }
        (Some(Object::Compositor), 0) => {
            client.objects.insert(word(0), Object::Surface);
        }
        (Some(Object::Shm), 0) => {
            client.objects.insert(word(0), Object::ShmPool);
        }
        (Some(Object::ShmPool), 0) => {
            let (width, height) = (word(2), word(3));
            client
                .objects
                .insert(word(0), Object::Buffer { width, height });
        }
        (Some(Object::LayerShell), 0) => {
            let Some(Object::Output(output)) = client.objects.get(&word(2)).copied() else {
                panic!("a curtain has to name its output");
            };
            let surface = word(1);
            client
                .objects
                .insert(word(0), Object::LayerSurface { surface, output });
        }
        (Some(Object::Surface), 1) => {
            if let Some(Object::Buffer { width, height }) = client.objects.get(&word(0)) {
                client.attached.insert(id, (word(0), *width, *height));
            }
        }
        (Some(Object::Surface), 6) => {
            let layer = client.objects.iter().find_map(|(layer, object)| {
                let Object::LayerSurface { surface, output } = object else {
                    return None;
                };
                (*surface == id).then_some((*layer, *output))
            });
            let Some((layer, output)) = layer else { return };
            let Some(output) = state.outputs.iter().find(|o| o.global == output) else {
                return;
            };
            match client.attached.remove(&id) {
                Some((buffer, width, height)) => {
                    state.painted.push((output.name.clone(), width, height));
                    if state.releases_at_once {
                        client.send_words(buffer, 0, &[]); // wl_buffer.release
                    }
                }
                // The initial commit has no buffer.
                None if state.configures_after == 0 => client.configure(layer, output),
                None => {
                    let waiting = (layer, state.configures_after, output.clone());
                    client.unconfigured.push(waiting);
                }
            }
        }
        (Some(Object::Buffer { .. }), 0) => {
            client.objects.remove(&id);
        }
        (Some(Object::LayerSurface { .. }), 7) => {
            client.objects.remove(&id);
        }
        _ => {}
    }
}

fn composed(cfg: &PosterConfig, width: u32, height: u32) -> HashMap<(u16, u16), ComposedPoster> {
    let poster = compose_poster(width, height, cfg, ArtworkSignature::capture(cfg)).unwrap();
    HashMap::from([((width as u16, height as u16), poster)])
}

#[test]
fn curtain_follows_new_artwork_new_sizes_and_returning_outputs() {
    let on_right = Rect::new(640, 0, 320, 180);
    let compositor = MockCompositor::start(
        true,
        &[("DP-1", Rect::new(0, 0, 640, 360)), ("DP-2", on_right)],
    );
    let _env = compositor.env("sway");
    let mut curtains = LayerShellManager::connect().unwrap();
    let mut cfg = PosterConfig::default();
    let mut targets = vec![("DP-2".to_string(), on_right)];
    // Commits have no reply, so a roundtrip tells when the compositor has seen them.
    let show = |curtains: &mut LayerShellManager,
                targets: &[(String, Rect)],
                cfg: &PosterConfig,
                cache: &HashMap<(u16, u16), ComposedPoster>| {
        curtains.sync_targets(targets, cfg, cache).unwrap();
        curtains.read_events().unwrap();
        compositor.painted()
    };
    let shown = |w, h| ("DP-2".to_string(), w, h);

    let old_artwork = composed(&cfg, 320, 180);
    show(&mut curtains, &targets, &cfg, &old_artwork);
    let painted = show(&mut curtains, &targets, &cfg, &old_artwork);
    assert_eq!(painted, [shown(320, 180)], "painted once");
    assert_eq!(curtains.active_outputs(), ["DP-2"]);

    // The configuration already names new artwork that is still being composed. Painting the old
    // composition as if it were the new one would leave the curtain one change behind.
    cfg.background_color = parse_hex_color("#204060").unwrap();
    let painted = show(&mut curtains, &targets, &cfg, &old_artwork);
    assert_eq!(painted.len(), 1, "old artwork is not painted as new");
    let painted = show(&mut curtains, &targets, &cfg, &composed(&cfg, 320, 180));
    assert_eq!(painted.len(), 2, "new artwork shows at once");

    // A new resolution or scale arrives as a new size for the surface.
    compositor.resize("DP-2", 400, 300);
    targets[0].1 = Rect::new(640, 0, 400, 300);
    let painted = show(&mut curtains, &targets, &cfg, &composed(&cfg, 400, 300));
    assert_eq!(painted.last(), Some(&shown(400, 300)));

    compositor.unplug("DP-2");
    curtains.read_events().unwrap();
    assert!(curtains.active_outputs().is_empty(), "nothing is claimed");
    compositor.plug("DP-2", targets[0].1);
    let painted = show(&mut curtains, &targets, &cfg, &composed(&cfg, 400, 300));
    assert_eq!(painted.len(), 4, "the returning output is covered");
    assert_eq!(curtains.active_outputs(), ["DP-2"]);
}

#[test]
fn backend_reports_a_dead_compositor() {
    let compositor = MockCompositor::start(true, &[("DP-1", Rect::new(0, 0, 640, 360))]);
    let _env = compositor.env("sway");
    let backend = WaylandBackend::connect().unwrap();
    assert_eq!(backend.connection_lost(), None);
    assert_eq!(backend.poster_surface_unavailable(), None);
    assert!(backend.supports_negative_origin());
    assert!(backend.primary_is_guessed());

    compositor.die();
    let reason = backend.connection_lost().expect("the loss is noticed");
    assert!(reason.contains("compositor"), "{reason}");
}

#[test]
fn backend_admits_that_it_cannot_draw_a_curtain() {
    let compositor = MockCompositor::start(false, &[("DP-1", Rect::new(0, 0, 640, 360))]);
    let _env = compositor.env("weston");
    let backend = WaylandBackend::connect().unwrap();
    let reason = backend.poster_surface_unavailable().unwrap();
    assert!(reason.contains("unsupported"), "{reason}");
    assert!(!backend.supports_negative_origin());
}

/// The mode controller on the real Wayland backend, as the daemon runs it.
struct Daemon {
    ctrl: ModeController<WaylandBackend>,
    state: PathBuf,
}

/// How Perdeon's mirror ends before the user looks at the monitors again.
enum Leaving {
    Mirror,
    PosterMode,
    Crash,
}

struct NoProcesses;

impl ProcessScanner for NoProcesses {
    fn running_matches(&mut self, _: &[String]) -> Vec<String> {
        Vec::new()
    }
}

impl Daemon {
    fn connect(compositor: &MockCompositor, general: &str) -> Self {
        let config = format!("[general]\n{general}\n[poster]\nbackground = \"\"\n");
        let config = Config::parse_str(&config).unwrap();
        let state = compositor.dir.path().join("state.json");
        let backend = WaylandBackend::connect().unwrap();
        let ctrl = ModeController::new(config, backend, state.clone(), true);
        Self { ctrl, state }
    }

    fn startup(&mut self) -> anyhow::Result<bool> {
        self.ctrl.startup(&mut NoProcesses, Instant::now())
    }

    fn start(compositor: &MockCompositor, general: &str) -> Self {
        let mut daemon = Self::connect(compositor, general);
        daemon.startup().unwrap();
        daemon
    }

    /// Like the event loop: a plain curtain first, while the picture is composed on the side.
    fn start_and_compose_artwork(&mut self) -> ComposedPoster {
        self.ctrl.set_nonblocking_artwork(true);
        self.startup().unwrap();
        let job = self.ctrl.take_pending_artwork_jobs().remove(0);
        let (width, height) = (job.width.into(), job.height.into());
        compose_poster(width, height, &job.poster_cfg, job.signature).unwrap()
    }

    fn leave_mirror(mut self, compositor: &MockCompositor, leaving: Leaving) {
        match leaving {
            Leaving::Mirror => {}
            Leaving::PosterMode => {
                self.ctrl.set_mode(RequestedMode::Poster).unwrap();
            }
            Leaving::Crash => self = Self::start(compositor, ""),
        }
        assert!(self.ctrl.shutdown());
    }

    fn curtains(&self) -> Vec<String> {
        self.ctrl.backend().poster_window_outputs()
    }

    fn poster_error(&self) -> Option<String> {
        self.ctrl.status(Instant::now()).poster_error
    }

    fn saved(&self) -> PersistedState {
        load_state(&self.state).unwrap().unwrap()
    }
}

#[test]
fn curtain_comes_back_when_only_its_own_connection_is_lost() {
    let compositor = MockCompositor::start(
        true,
        &[
            ("DP-1", Rect::new(0, 0, 640, 360)),
            ("DP-2", Rect::new(640, 0, 640, 360)),
        ],
    );
    let _env = compositor.env("sway");
    let mut daemon = Daemon::start(&compositor, "");
    assert_eq!(daemon.curtains(), ["DP-2"]);

    compositor.drop_curtain_clients();
    assert_eq!(daemon.ctrl.backend().connection_lost(), None);
    let noticed = daemon.ctrl.check_artwork_reload(false);
    assert!(noticed.is_err(), "the first look finds the connection dead");
    assert_eq!(daemon.ctrl.backend().poster_surface_unavailable(), None);
    daemon.ctrl.check_artwork_reload(false).unwrap();
    assert_eq!(daemon.curtains(), ["DP-2"]);
    assert_eq!(daemon.poster_error(), None);
}

#[test]
fn uncovered_outputs_are_reported_by_name() {
    let (left, right) = (Rect::new(0, 0, 640, 360), Rect::new(640, 0, 640, 360));
    let compositor = MockCompositor::start(true, &[("DP-1", left), ("DP-2", right)]);
    let _env = compositor.env("sway");
    let mut curtains = LayerShellManager::connect().unwrap();
    let cfg = PosterConfig::default();
    let targets = [("DP-2".to_string(), right), ("DP-9".to_string(), left)];
    let error = curtains.sync_targets(&targets, &cfg, &HashMap::new());
    let error = error.unwrap_err().to_string();
    assert!(error.contains("DP-9") && !error.contains("DP-2"), "{error}");
    assert_eq!(curtains.active_outputs(), ["DP-2"], "the others are drawn");
}

#[test]
fn a_compositor_that_sends_the_size_late_is_waited_for() {
    let right = Rect::new(640, 0, 640, 360);
    let compositor = MockCompositor::start(true, &[("DP-2", right)]);
    compositor.state.lock().unwrap().configures_after = 3;
    let _env = compositor.env("sway");
    let mut curtains = LayerShellManager::connect().unwrap();
    let targets = [("DP-2".to_string(), right)];
    let cfg = PosterConfig::default();
    curtains
        .sync_targets(&targets, &cfg, &HashMap::new())
        .unwrap();
    assert_eq!(curtains.active_outputs(), ["DP-2"]);

    // One that never sends it is reported, not waited for without end.
    curtains.clear_all();
    compositor.state.lock().unwrap().configures_after = u32::MAX;
    let error = curtains.sync_targets(&targets, &cfg, &HashMap::new());
    assert!(error.unwrap_err().to_string().contains("DP-2"));
}

#[test]
fn video_only_repaints_existing_layers_and_keeps_a_bounded_set_of_buffers() {
    let area = Rect::new(0, 0, 320, 180);
    let compositor = MockCompositor::start(true, &[("DP-2", area)]);
    compositor.state.lock().unwrap().releases_at_once = true;
    let _env = compositor.env("sway");
    let mut curtains = LayerShellManager::connect().unwrap();
    let targets = [("DP-2".to_string(), area)];
    let cfg = PosterConfig::default();
    let sig = ArtworkSignature::capture(&cfg);
    let mut artwork = composed(&cfg, 320, 180);
    curtains
        .sync_targets(&targets, &cfg, &HashMap::new())
        .unwrap();
    for frame in 1..=16 {
        artwork.get_mut(&(320, 180)).unwrap().frame = Some(frame);
        curtains
            .present_frame(&targets, &cfg, &artwork, &sig)
            .unwrap();
        curtains.read_events().unwrap();
        assert!(compositor.buffers() <= 2);
    }
    assert_eq!(compositor.painted().len(), 17);
    curtains.clear_all();
    assert!(curtains
        .present_frame(&targets, &cfg, &artwork, &sig)
        .is_err());
    curtains.read_events().unwrap();
    assert_eq!(compositor.buffers(), 0);
    assert!(curtains.active_outputs().is_empty());
}

#[test]
fn replaced_buffers_are_freed_when_they_were_released_early() {
    let area = Rect::new(0, 0, 320, 180);
    let compositor = MockCompositor::start(true, &[("DP-2", area)]);
    compositor.state.lock().unwrap().releases_at_once = true;
    let _env = compositor.env("sway");
    let mut curtains = LayerShellManager::connect().unwrap();
    let targets = [("DP-2".to_string(), area)];
    let mut cfg = PosterConfig::default();
    curtains
        .sync_targets(&targets, &cfg, &HashMap::new())
        .unwrap();
    for color in ["#204060", "#604020", "#206040"] {
        cfg.background_color = parse_hex_color(color).unwrap();
        let artwork = composed(&cfg, 320, 180);
        curtains.sync_targets(&targets, &cfg, &artwork).unwrap();
        curtains.read_events().unwrap();
        assert_eq!(compositor.buffers(), 1, "only the visible one is left");
    }
    assert_eq!(compositor.painted().len(), 4);
}

// ---------------------------------------------------------------------------
// Reading the layout back
// ---------------------------------------------------------------------------

/// Answers like Sway. `obedient` decides whether it does what it says.
fn fake_sway(path: &Path, obedient: bool) -> Arc<Mutex<Vec<String>>> {
    let listener = UnixListener::bind(path).unwrap();
    let commands = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&commands);
    thread::spawn(move || {
        let mut left = 640;
        for mut stream in listener.incoming().flatten() {
            let mut header = [0u8; 14];
            stream.read_exact(&mut header).unwrap();
            let length = u32::from_le_bytes(header[6..10].try_into().unwrap());
            let mut payload = vec![0u8; length as usize];
            stream.read_exact(&mut payload).unwrap();
            let reply = if header[10] == 0 {
                let command = String::from_utf8(payload).unwrap();
                if obedient {
                    // output NAME enable pos X Y ...
                    left = command.split(' ').nth(4).unwrap().parse().unwrap();
                }
                log.lock().unwrap().push(command);
                r#"[{"success": true}]"#.to_string()
            } else {
                let output = |id: u32, name: &str, x: i32| {
                    format!(
                        r#"{{"id": {id}, "name": "{name}", "active": true, "scale": 1.0, "transform": "normal",
                        "rect": {{"x": {x}, "y": 0, "width": 640, "height": 360}},
                        "current_mode": {{"width": 640, "height": 360, "refresh": 60000}}, "modes": []}}"#
                    )
                };
                format!("[{}, {}]", output(1, "DP-1", 0), output(2, "DP-2", left))
            };
            header[6..10].copy_from_slice(&(reply.len() as u32).to_le_bytes());
            stream.write_all(&header).unwrap();
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    commands
}

/// The live layout as a plan.
fn plan_of(topology: &ScreenTopology) -> LayoutPlan {
    let outputs: Vec<OutputPlan> = topology
        .outputs
        .iter()
        .filter_map(|o| {
            let rect = o.geometry?;
            Some(OutputPlan {
                output_id: o.id,
                name: o.name.clone(),
                crtc: o.crtc?,
                x: rect.x,
                y: rect.y,
                mode_id: o.current_mode.as_ref()?.id,
                width: rect.width,
                height: rect.height,
                rotation: o.rotation,
                is_primary: o.is_primary,
            })
        })
        .collect();
    LayoutPlan {
        screen_width: topology.screen_width,
        screen_height: topology.screen_height,
        primary_output_id: outputs.iter().find(|o| o.is_primary).unwrap().output_id,
        outputs,
    }
}

/// The live layout with one output moved.
fn moved(topology: &ScreenTopology, name: &str, x: i16, y: i16) -> LayoutPlan {
    let mut plan = plan_of(topology);
    let output = plan.outputs.iter_mut().find(|o| o.name == name).unwrap();
    (output.x, output.y) = (x, y);
    plan
}

#[test]
fn success_is_reported_only_when_the_compositor_shows_the_layout() {
    let compositor = MockCompositor::start(true, &[("DP-1", Rect::new(0, 0, 640, 360))]);
    for obedient in [true, false] {
        let mut env = compositor.env("sway");
        let socket = compositor.dir.path().join(format!("sway-{obedient}"));
        let commands = fake_sway(&socket, obedient);
        env.set("SWAYSOCK", socket.to_str());

        let mut backend = WaylandBackend::connect().unwrap();
        let topology = backend.query_topology().unwrap();
        let unchanged = backend.apply_layout_for_poster(&topology, &plan_of(&topology));
        assert!(!unchanged.unwrap(), "a layout in effect is left alone");
        assert!(commands.lock().unwrap().is_empty());

        let result = backend.apply_layout_for_poster(&topology, &moved(&topology, "DP-2", 800, 0));
        if obedient {
            assert!(result.unwrap());
            let sent = commands.lock().unwrap().clone();
            assert_eq!(
                sent.len(),
                1,
                "only the output that moved is touched: {sent:?}"
            );
        } else {
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains("DP-2 is at 640,0 instead of 800,0"),
                "{error}"
            );
        }
    }
}

#[test]
fn outputs_that_mirror_each_other_need_the_same_place_but_not_their_planned_mode() {
    let pair = mutter_state(true);
    let mut wanted = pair.clone();
    wanted.monitors[1] = mutter_state(false).monitors[1].clone(); // 3840x2160
    let wanted = convert_mutter_state_to_topology(&wanted);
    let plan = plan_of(&wanted);
    let live = convert_mutter_state_to_topology(&pair);
    assert_eq!(check_layout(&wanted, &live, &plan, false, &[]), Ok(()));

    let apart = convert_mutter_state_to_topology(&mutter_state(false));
    let problem = check_layout(&wanted, &apart, &plan, false, &[]).unwrap_err();
    assert!(problem.contains("HDMI-1 is at 1920,0"), "{problem}");
}

/// Sway has no id for an output that is off and lists it last. The first real output has id 3.
#[test]
fn sway_output_that_is_off_can_be_placed_next_to_two_active_ones() {
    let output = |id: &str, name: &str, active: bool, x: i32| {
        format!(
            r#"{{"id": {id}, "name": "{name}", "active": {active}, "scale": 1.0, "transform": "normal",
            "rect": {{"x": {x}, "y": 0, "width": 1920, "height": 1080}},
            "modes": [{{"width": 1920, "height": 1080, "refresh": 60000}}]
            {}}}"#,
            if active {
                r#", "current_mode": {"width": 1920, "height": 1080, "refresh": 60000}"#
            } else {
                ""
            }
        )
    };
    let topology = parse_sway_outputs_json(&format!(
        "[{}, {}, {}]",
        output("4", "eDP-1", true, 0),
        output("3", "DP-1", true, 1920),
        output("null", "DP-2", false, 0),
    ))
    .unwrap();
    let ids: BTreeSet<u32> = topology.outputs.iter().map(|o| o.id).collect();
    assert_eq!(ids.len(), 3);

    let config = Config::parse_str("").unwrap();
    let roles = resolve_roles(&topology, &config).unwrap();
    let plan =
        plan_poster_layout_with_origin(&topology, &roles, &config.mirror, None, true).unwrap();
    let placed = plan.outputs.iter().find(|o| o.name == "DP-2").unwrap();
    assert_eq!((placed.x, placed.y), (3840, 0));
}

// ---------------------------------------------------------------------------
// KDE Plasma
// ---------------------------------------------------------------------------

/// `{source}` is the output shown by DP-2. DP-1 has no `enabled`, as an output that cannot be
/// switched off.
const KSCREEN: &str = r#"{"outputs": [
    {"id": 1, "name": "DP-1", "connected": true, "priority": 1, "replicationSource": 0,
     "rotation": 1, "scale": 1, "pos": {"x": 0, "y": 0}, "currentModeId": "1",
     "modes": [{"id": "1", "refreshRate": 60.0, "size": {"width": 1920, "height": 1080}}]},
    {"id": 2, "name": "DP-2", "connected": true, "enabled": true, "priority": 2,
     "replicationSource": {source}, "rotation": 2, "scale": 1.5, "pos": {"x": 1920, "y": 200},
     "currentModeId": "7",
     "modes": [{"id": "7", "refreshRate": 60.0, "size": {"width": 3840, "height": 2160}},
               {"id": "8", "refreshRate": 60.0, "size": {"width": 1920, "height": 1080}}]}
]}"#;

fn kscreen(source: u32) -> String {
    KSCREEN.replace("{source}", &source.to_string())
}

#[test]
fn kscreen_mirroring_and_missing_fields_are_understood() {
    let extended = parse_kscreen_json(&kscreen(0)).unwrap();
    assert!(extended.outputs[0].geometry.is_some());
    assert!(extended.outputs[0].is_primary, "lowest priority");
    assert_eq!(
        extended.outputs[1].geometry,
        Some(Rect::new(1920, 200, 1440, 2560))
    );

    let mirrored = parse_kscreen_json(&kscreen(1)).unwrap();
    assert_eq!(mirrored.outputs[1].geometry, mirrored.outputs[0].geometry);
}

#[test]
fn kscreen_gets_only_the_settings_that_have_to_change() {
    let extended = parse_kscreen_json(&kscreen(0)).unwrap();
    let plan = plan_of(&extended);
    let args = |raw: &str, plan: &LayoutPlan, off: &[String]| {
        kscreen_layout_args(raw, &extended, plan, off).unwrap()
    };
    assert!(args(&kscreen(0), &plan, &[]).is_empty());

    // Plasma 6.3 drops the whole command line when it contains `.mirror.none`.
    assert_eq!(
        args(&kscreen(0), &moved(&extended, "DP-2", 1920, 0), &[]),
        ["output.DP-2.position.1920,0"]
    );
    assert_eq!(args(&kscreen(1), &plan, &[]), ["output.DP-2.mirror.none"]);

    let mut alone = plan.clone();
    alone.outputs.pop();
    assert!(args(&kscreen(0), &alone, &[]).is_empty());
    assert_eq!(
        args(&kscreen(0), &alone, &["DP-2".to_string()]),
        ["output.DP-2.disable"]
    );

    // Outputs that mirror each other are recorded with the size of the one they show, here DP-2.
    let mut pair = moved(&extended, "DP-2", 0, 0);
    pair.primary_output_id = 0;
    (pair.outputs[0].width, pair.outputs[0].height) = (1440, 2560);
    assert_eq!(
        args(&kscreen(0), &pair, &[]),
        ["output.DP-1.mirror.DP-2", "output.DP-2.position.0,0"]
    );
}

/// Behaves like `kscreen-doctor`: no `--version`, and exit code 0 whatever it is asked to change.
fn fake_kscreen_doctor(dir: &Path, name: &str, help: &str) -> PathBuf {
    let bin = dir.join(name);
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("layout.json"), kscreen(0)).unwrap();
    let script = format!(
        "#!/bin/sh\ncase $1 in\n-j) cat {}/layout.json ;;\n--help) echo '{help}' ;;\n--version) exit 1 ;;\nesac\n",
        bin.display()
    );
    let tool = bin.join("kscreen-doctor");
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

#[test]
fn kde_mirroring_is_refused_or_verified_but_never_assumed() {
    let compositor = MockCompositor::start(true, &[("DP-1", Rect::new(0, 0, 640, 360))]);
    let mut env = compositor.env("KDE");
    let path = std::env::var("PATH").unwrap();
    let with_tool = |bin: PathBuf| format!("{}:{path}", bin.display());
    let dir = compositor.dir.path();

    let old = fake_kscreen_doctor(dir, "plasma-6.3", "output.HDMI-2.scale.2");
    env.set("PATH", Some(&with_tool(old)));
    assert!(has_kscreen_doctor(), "the tool has no --version");
    assert!(!kscreen_doctor_can_mirror());
    let error = apply_kscreen_mirror("DP-1", &["DP-2".to_string()], &[]).unwrap_err();
    assert!(error.to_string().contains("unsupported"), "{error}");

    let new = fake_kscreen_doctor(dir, "plasma-6.8", "output.HDMI-2.mirror.HDMI-1");
    env.set("PATH", Some(&with_tool(new)));
    assert!(kscreen_doctor_can_mirror());
    let mut backend = WaylandBackend::connect().unwrap();
    assert!(!backend.supports_negative_origin());
    let topology = backend.query_topology().unwrap();
    assert!(!backend.primary_is_guessed(), "kscreen-doctor names it");
    let error = backend
        .apply_layout_for_mirror(&topology, &moved(&topology, "DP-2", 0, 0))
        .unwrap_err()
        .to_string();
    assert!(error.contains("DP-2 does not mirror DP-1"), "{error}");
}

#[test]
fn kde_capabilities_depend_on_what_kscreen_doctor_can_do() {
    let mirroring = |has_kscreen_mirror| {
        let probe = CapabilityProbe {
            has_kscreen_doctor: true,
            has_kscreen_mirror,
            ..Default::default()
        };
        build_capabilities_with_probe(DisplayServerKind::WaylandKwin, "KDE".into(), &probe, vec![])
            .mirroring
            .state
    };
    assert_eq!(mirroring(false), CapabilityState::Unsupported);
    assert_eq!(mirroring(true), CapabilityState::Degraded);
}

/// A `kscreen-doctor` that remembers what it is told. Outputs are 640x360 and named DP-1, DP-2, ...
struct FakePlasma {
    bin: PathBuf,
}

impl FakePlasma {
    const TOOL: &'static str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
[ ! -e broken ] || { echo "cannot load Qt platform plugin" >&2; exit 1; }
save() {
    echo "id=$id enabled=$enabled priority=$priority source=$source x=$x y=$y" >"outputs/$1"
}
case $1 in
--help) echo "output.<name>.mirror.<source>"; exit ;;
-j)
    comma=
    echo '{"outputs": ['
    for file in outputs/*; do
        . "./$file"
        cat <<JSON
$comma {"id": $id, "name": "${file#outputs/}", "connected": true, "enabled": $enabled,
 "priority": $priority, "replicationSource": $source, "rotation": 1, "scale": 1,
 "pos": {"x": $x, "y": $y}, "currentModeId": "1",
 "modes": [{"id": "1", "refreshRate": 60.0, "size": {"width": 640, "height": 360}}]}
JSON
        comma=,
    done
    echo ']}'
    exit ;;
esac
for argument; do
    name=${argument#output.}
    setting=${name#*.} name=${name%%.*}
    case $setting in
    mirror.none) new=0 ;;
    mirror.*) [ ! -e no-mirror ] || continue; new=$(. "./outputs/${setting#mirror.}"; echo "$id") ;;
    esac
    . "./outputs/$name"
    case $setting in
    enable) enabled=true ;;
    disable) enabled=false ;;
    mirror.*) source=$new ;;
    position.*) x=${setting#position.} y=${x#*,} x=${x%,*} ;;
    priority.*) priority=${setting#priority.} ;;
    esac
    save "$name"
done
"#;

    /// `outputs` are name, position (`None` when switched off), priority and id of the source.
    fn install(dir: &Path, outputs: &[(&str, Option<i32>, u32, u32)]) -> Self {
        let bin = dir.join("plasma");
        std::fs::create_dir_all(bin.join("outputs")).unwrap();
        for (id, (name, x, priority, source)) in (1..).zip(outputs) {
            let line = format!(
                "id={id} enabled={} priority={priority} source={source} x={} y=0\n",
                x.is_some(),
                x.unwrap_or(0)
            );
            std::fs::write(bin.join("outputs").join(name), line).unwrap();
        }
        let tool = bin.join("kscreen-doctor");
        std::fs::write(&tool, Self::TOOL).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { bin }
    }

    fn path(&self) -> String {
        format!("{}:{}", self.bin.display(), std::env::var("PATH").unwrap())
    }

    /// Makes the tool fail in a certain way, or lets it work again.
    fn set(&self, flag: &str, on: bool) {
        let flag = self.bin.join(flag);
        if on {
            std::fs::write(flag, "").unwrap();
        } else {
            std::fs::remove_file(flag).unwrap();
        }
    }

    fn layout(&self) -> Vec<String> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(self.bin.join("outputs"))
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        files.sort();
        files
            .iter()
            .map(|file| std::fs::read_to_string(file).unwrap())
            .collect()
    }
}

/// The poster monitor is on the left and the main monitor of the user on the right.
const POSTER_ON_LEFT: [(&str, Rect); 2] = [
    ("DP-1", Rect::new(0, 0, 640, 360)),
    ("DP-2", Rect::new(640, 0, 640, 360)),
];

#[test]
fn kde_main_monitor_stays_free_while_kscreen_doctor_fails() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("KDE");
    let outputs = [("DP-1", Some(0), 2, 0), ("DP-2", Some(640), 1, 0)];
    let plasma = FakePlasma::install(compositor.dir.path(), &outputs);
    env.set("PATH", Some(&plasma.path()));

    // It fails while the daemon runs.
    let mut daemon = Daemon::start(&compositor, "");
    assert_eq!(daemon.curtains(), ["DP-1"]);
    plasma.set("broken", true);
    for _ in 0..2 {
        assert!(daemon.ctrl.on_topology_changed().is_err());
        assert_eq!(daemon.curtains(), ["DP-1"], "nothing moves on a guess");
    }
    let refused = daemon.ctrl.set_mode(RequestedMode::Poster).unwrap_err();
    assert!(refused.to_string().contains("kscreen-doctor"), "{refused}");
    plasma.set("broken", false);
    let later = Instant::now() + Duration::from_secs(120);
    let retried = daemon.ctrl.retry_startup_if_needed(&mut NoProcesses, later);
    assert!(retried.unwrap());
    assert_eq!(daemon.curtains(), ["DP-1"]);
    drop(daemon);

    // It fails when the daemon starts.
    plasma.set("broken", true);
    let mut daemon = Daemon::connect(&compositor, "");
    assert!(daemon.startup().is_err());
    assert!(daemon.curtains().is_empty(), "no guess at the start either");
    plasma.set("broken", false);
    daemon.startup().unwrap();
    assert_eq!(daemon.curtains(), ["DP-1"]);
}

/// Composing a picture takes a moment. When the user mirrors the displays meanwhile, its place shows
/// the main monitor, so the picture has to wait until the daemon has looked at the new layout.
#[test]
fn kde_artwork_that_is_ready_after_the_user_mirrored_waits() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("KDE");
    let extended = [("DP-1", Some(0), 2, 0), ("DP-2", Some(640), 1, 0)];
    let mirrored = [("DP-1", Some(0), 2, 2), ("DP-2", Some(0), 1, 0)];
    let plasma = FakePlasma::install(compositor.dir.path(), &extended);
    env.set("PATH", Some(&plasma.path()));
    let mut daemon = Daemon::connect(&compositor, "");
    let artwork = daemon.start_and_compose_artwork();
    // Reading the layout makes a round trip, after which the compositor has seen every picture.
    let paints = |daemon: &mut Daemon| {
        daemon.ctrl.backend_mut().query_topology().unwrap();
        compositor.painted().len()
    };
    assert_eq!(paints(&mut daemon), 1, "the plain curtain");

    FakePlasma::install(compositor.dir.path(), &mirrored);
    daemon.ctrl.apply_composed_poster(artwork).unwrap();
    assert_eq!(paints(&mut daemon), 1, "it may be the main monitor");

    // The mirror is gone again before anybody noticed: the periodic check shows the picture.
    FakePlasma::install(compositor.dir.path(), &extended);
    daemon.ctrl.check_artwork_reload(false).unwrap();
    assert_eq!(paints(&mut daemon), 2);
}

#[test]
fn kde_mirror_of_the_user_survives_a_failing_kscreen_doctor() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("KDE");
    // DP-1 shows the picture of DP-2, the main monitor.
    let outputs = [("DP-1", Some(0), 2, 2), ("DP-2", Some(640), 1, 0)];
    let plasma = FakePlasma::install(compositor.dir.path(), &outputs);
    env.set("PATH", Some(&plasma.path()));
    let mut daemon = Daemon::start(&compositor, "");
    assert!(daemon.saved().original.is_some());

    plasma.set("broken", true);
    assert!(daemon.ctrl.on_topology_changed().is_err());
    plasma.set("broken", false);
    daemon.ctrl.on_topology_changed().unwrap();
    assert!(daemon.saved().original.is_some(), "still known");
    daemon.ctrl.shutdown();
    assert!(plasma.layout()[0].contains("source=2"), "mirrored again");
}

#[test]
fn kde_without_kscreen_doctor_needs_to_be_told_the_main_monitor() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("KDE");
    let empty = compositor.dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    env.set("PATH", empty.to_str());

    let mut daemon = Daemon::connect(&compositor, "");
    let refused = daemon.startup().unwrap_err().to_string();
    assert!(refused.contains("general.primary"), "{refused}");
    assert!(daemon.curtains().is_empty());
    assert_eq!(daemon.poster_error(), Some(refused));

    // What the user names is not a guess.
    let daemon = Daemon::start(&compositor, "poster_outputs = [\"DP-2\"]");
    assert_eq!(daemon.curtains(), ["DP-2"]);
    let daemon = Daemon::start(&compositor, "primary = \"DP-2\"");
    assert_eq!(daemon.curtains(), ["DP-1"]);
}

/// `DP-2` shows the picture of `DP-1`; the main monitor stands alone.
const MAIN_AND_ONE_OF_A_PAIR: [(&str, Rect); 2] = [
    ("eDP-1", Rect::new(0, 0, 640, 360)),
    ("DP-1", Rect::new(640, 0, 640, 360)),
];

const THREE: [(&str, Rect); 3] = [
    ("eDP-1", Rect::new(0, 0, 640, 360)),
    ("DP-1", Rect::new(640, 0, 640, 360)),
    ("DP-2", Rect::new(1280, 0, 640, 360)),
];

#[test]
fn kde_monitors_mirror_each_other_after_quitting_as_they_did_before() {
    let main_monitor = ("eDP-1", Some(0), 1, 0);
    // KWin keeps the position a replica had, and lists the outputs in an order of its own.
    let two_posters = [
        ("DP-1", Some(1280), 2, 2),
        ("DP-2", Some(640), 3, 0),
        main_monitor,
    ];
    // Poster mode places the two side by side. As both have the same size, nothing tells afterwards
    // which one was the source.
    let two_posters_in_order = [
        ("DP-1", Some(640), 2, 0),
        ("DP-2", Some(1280), 3, 1),
        main_monitor,
    ];
    let main_and_one = [
        ("DP-1", Some(0), 2, 3),
        ("DP-2", Some(640), 3, 0),
        main_monitor,
    ];
    for (outputs, leaving) in [
        (two_posters, Leaving::Mirror),
        (two_posters_in_order, Leaving::PosterMode),
        (two_posters_in_order, Leaving::Crash),
        (main_and_one, Leaving::Mirror),
        (main_and_one, Leaving::PosterMode),
    ] {
        let compositor = MockCompositor::start(true, &THREE);
        let mut env = compositor.env("KDE");
        let plasma = FakePlasma::install(compositor.dir.path(), &outputs);
        env.set("PATH", Some(&plasma.path()));
        let before = plasma.layout();

        let mut daemon = Daemon::start(&compositor, "");
        daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        assert!(plasma.layout()[..2].iter().all(|o| o.contains("source=3")));
        daemon.leave_mirror(&compositor, leaving);
        // The position of an output that shows another one means nothing.
        let shown = |layout: Vec<String>| -> Vec<String> {
            let place = |o: &String| o.contains("source=0").then_some(o.len());
            let end = |o: &String| place(o).or(o.find(" x=")).unwrap();
            layout.iter().map(|o| o[..end(o)].to_string()).collect()
        };
        assert_eq!(shown(plasma.layout()), shown(before));
    }
}

#[test]
fn kde_pair_of_poster_monitors_survives_the_placing_of_another_one() {
    let compositor = MockCompositor::start(true, &MAIN_AND_ONE_OF_A_PAIR);
    let mut env = compositor.env("KDE");
    let outputs = [
        ("DP-1", Some(640), 2, 0),
        ("DP-2", Some(640), 3, 1),
        ("HDMI-1", None, 4, 0),
        ("eDP-1", Some(0), 1, 0),
    ];
    let plasma = FakePlasma::install(compositor.dir.path(), &outputs);
    env.set("PATH", Some(&plasma.path()));
    let before = plasma.layout();
    let mut daemon = Daemon::connect(&compositor, "");
    let _ = daemon.startup(); // this mock has no surface for the new monitor
    let after = plasma.layout();
    assert!(after[2].contains("enabled=true"), "{after:?}");
    assert_eq!(after[..2], before[..2]);
}

#[test]
fn kde_mirror_of_the_user_is_put_back_with_the_outputs_that_were_off() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("KDE");
    let outputs = [
        ("DP-1", Some(0), 1, 0),
        ("DP-2", Some(0), 2, 1),
        ("eDP-1", None, 3, 0),
    ];
    let plasma = FakePlasma::install(compositor.dir.path(), &outputs);
    env.set("PATH", Some(&plasma.path()));
    let is_back = || {
        let layout = plasma.layout();
        layout[1].contains("source=1") && layout[2].contains("enabled=false")
    };

    let mut daemon = Daemon::start(&compositor, "");
    assert!(plasma.layout().iter().all(|o| o.contains("source=0")));
    assert!(plasma.layout()[2].contains("enabled=true"));
    daemon.ctrl.shutdown();
    assert!(is_back(), "{:?}", plasma.layout());
    assert_eq!(daemon.saved().original, None);

    // If it cannot be put back, the next run still knows it.
    let mut daemon = Daemon::start(&compositor, "");
    plasma.set("no-mirror", true);
    daemon.ctrl.shutdown();
    assert!(!is_back());
    assert!(daemon.saved().original.is_some());
    plasma.set("no-mirror", false);
    let mut daemon = Daemon::start(&compositor, "");
    daemon.ctrl.shutdown();
    assert!(is_back(), "{:?}", plasma.layout());
    assert_eq!(daemon.saved().original, None);
}

// ---------------------------------------------------------------------------
// Hyprland
// ---------------------------------------------------------------------------

#[test]
fn hyprland_mirrors_and_disabled_monitors_are_understood() {
    let monitor = |id: i32, name: &str, x: i32, mirror: &str, disabled: bool| {
        format!(
            r#"{{"id": {id}, "name": "{name}", "width": 1920, "height": 1080, "refreshRate": 59.94,
            "x": {x}, "y": 0, "scale": 1.0, "transform": 0, "focused": false, "disabled": {disabled},
            "mirrorOf": "{mirror}", "currentFormat": "XRGB8888",
            "availableModes": ["1920x1080@60.00Hz", "1920x1080@59.94Hz"]}}"#
        )
    };
    let raw = format!(
        "[{}, {}, {}, {}]",
        monitor(1, "DP-1", 0, "none", false),
        monitor(2, "DP-2", 1920, "1", false),
        monitor(-1, "DP-3", 0, "none", true),
        monitor(-1, "DP-4", 0, "none", true),
    );
    let topology = parse_hyprland_monitors_json(&raw).unwrap();
    let output = |name: &str| topology.find_output(name).unwrap();
    assert_eq!(output("DP-2").geometry, output("DP-1").geometry);
    assert!(output("DP-1").is_primary);
    assert_eq!(output("DP-3").geometry, None);
    assert_ne!(output("DP-3").id, output("DP-4").id);
    let mode = output("DP-1").current_mode.as_ref().unwrap();
    assert_eq!(mode.id, 2, "59.94 Hz is not mistaken for 60 Hz");
}

/// Answers every request like a Hyprland of the given generation and returns what it was asked.
fn fake_hyprland(path: &Path, lua: bool) -> Arc<Mutex<Vec<String>>> {
    let listener = UnixListener::bind(path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = vec![0u8; 4096];
            let length = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let known = request.starts_with(if lua { "eval " } else { "keyword " });
            log.lock().unwrap().push(request);
            let reply = if known { "ok" } else { "unknown request" };
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    requests
}

#[test]
fn hyprland_rules_reach_both_configuration_languages() {
    let dir = TempDir::new().unwrap();
    let mirror = HyprlandRule {
        name: "DP-2".into(),
        enabled: true,
        mode: Some((3840, 2160, 60.0)),
        x: 1920,
        y: 0,
        scale: 1.5,
        transform: 1,
        kept_settings: String::new(),
        mirror: Some("DP-1".into()),
    };
    let off = HyprlandRule {
        name: "DP-3".into(),
        enabled: false,
        ..mirror.clone()
    };

    let socket = dir.path().join("keyword");
    let requests = fake_hyprland(&socket, false);
    send_hyprland_rules(&socket, &[mirror.clone(), off.clone()]).unwrap();
    assert_eq!(
        *requests.lock().unwrap(),
        [
            "keyword monitor DP-2,3840x2160@60.000,1920x0,1.5,transform,1,mirror,DP-1",
            "keyword monitor DP-3,disable"
        ]
    );

    // 0.57 dropped `keyword`. Rules are merged there, so leaving a mirror has to be said explicitly.
    let socket = dir.path().join("eval");
    let requests = fake_hyprland(&socket, true);
    let extended = HyprlandRule {
        mirror: None,
        ..mirror
    };
    send_hyprland_rules(&socket, &[extended, off]).unwrap();
    let sent = requests.lock().unwrap().last().unwrap().clone();
    let expected = "eval hl.monitor({ output = \"DP-2\", disabled = false, \
                    mode = \"3840x2160@60.000\", position = \"1920x0\", scale = 1.5, transform = 1, \
                    mirror = \"\" })\nhl.monitor({ output = \"DP-3\", disabled = true })";
    assert_eq!(sent, expected);
}

/// A Hyprland with the classic configuration that does what it is told. A new rule for a monitor
/// replaces the old one there, so whatever the rule does not name falls back to its default. It
/// takes effect a little later, monitor by monitor and not in the order the rules came in.
fn classic_hyprland(runtime_dir: &Path, monitors: Value) -> Arc<Mutex<Value>> {
    let dir = runtime_dir.join("hypr").join("classic");
    std::fs::create_dir_all(&dir).unwrap();
    let listener = UnixListener::bind(dir.join(".socket.sock")).unwrap();
    let state = Arc::new(Mutex::new(monitors));
    let shared = Arc::clone(&state);
    thread::spawn(move || {
        let mut rules: BTreeMap<usize, String> = BTreeMap::new();
        for mut stream in listener.incoming().flatten() {
            let mut request = vec![0u8; 4096];
            let length = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let mut monitors = shared.lock().unwrap();
            let monitors = monitors.as_array_mut().unwrap();
            let reply = match request.strip_prefix("keyword monitor ") {
                Some(rule) => {
                    let name = rule.split(',').next().unwrap();
                    let monitor = monitors.iter().position(|m| m["name"] == name);
                    rules.insert(monitor.unwrap(), rule.to_string());
                    "ok".to_string()
                }
                None => {
                    for rule in std::mem::take(&mut rules).values() {
                        apply_classic_rule(monitors, rule);
                    }
                    json!(monitors).to_string()
                }
            };
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    state
}

fn apply_classic_rule(monitors: &mut [Value], rule: &str) {
    let words: Vec<&str> = rule.split(',').collect();
    let option = |name: &str| {
        let at = words.iter().position(|w| *w == name)?;
        Some(words[at + 1])
    };
    let number = |name: &str| option(name).map_or(1.0, |v| v.parse::<f64>().unwrap());
    let mut source = option("mirror").map(|source| {
        let source = monitors.iter().find(|m| m["name"] == source).unwrap();
        let is_mirror = source["mirrorOf"] != "none";
        (source["id"].to_string(), is_mirror)
    });
    let monitor = monitors.iter_mut().find(|m| m["name"] == words[0]);
    let monitor = monitor.unwrap();
    if let Some((source, true)) = &mut source {
        // "Cannot mirror a mirror!" goes to its log, and everything stays as it is.
        *source = monitor["mirrorOf"].as_str().unwrap().to_string();
    }
    let source = source.map(|(id, _)| id);
    monitor["disabled"] = (words[1] == "disable").into();
    if words[1] == "disable" {
        return;
    }
    let (x, y) = words[2].split_once('x').unwrap();
    monitor["x"] = x.parse::<i32>().unwrap().into();
    monitor["y"] = y.parse::<i32>().unwrap().into();
    monitor["mirrorOf"] = source.unwrap_or("none".into()).into();
    monitor["colorManagementPreset"] = option("cm").unwrap_or("srgb").into();
    monitor["sdrBrightness"] = number("sdrbrightness").into();
    monitor["sdrSaturation"] = number("sdrsaturation").into();
    monitor["vrr"] = (option("vrr") == Some("1")).into();
}

fn hypr_monitor(id: i32, name: &str, x: i32) -> Value {
    json!({
        "id": id, "name": name, "width": 640, "height": 360, "refreshRate": 60.0, "x": x, "y": 0,
        "scale": 1.0, "transform": 0, "focused": false, "disabled": false, "mirrorOf": "none",
        "currentFormat": "XRGB8888", "availableModes": ["640x360@60.00Hz"], "vrr": false,
        "colorManagementPreset": "srgb", "sdrBrightness": 1.0, "sdrSaturation": 1.0
    })
}

#[test]
fn hyprland_mirror_of_the_user_is_put_back_with_the_monitors_that_were_off() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("Hyprland");
    let mut monitors = [
        hypr_monitor(0, "DP-1", 0),
        hypr_monitor(1, "DP-2", 640),
        hypr_monitor(-1, "eDP-1", 0),
    ];
    monitors[1]["mirrorOf"] = "0".into();
    monitors[2]["disabled"] = true.into();
    let state = classic_hyprland(compositor.dir.path(), json!(monitors));
    env.set("HYPRLAND_INSTANCE_SIGNATURE", Some("classic"));

    let mut daemon = Daemon::start(&compositor, "");
    assert_eq!(state.lock().unwrap()[1]["mirrorOf"], "none");
    assert_eq!(state.lock().unwrap()[2]["disabled"], false);
    daemon.ctrl.shutdown();
    let after = state.lock().unwrap().clone();
    assert_eq!(after[1]["mirrorOf"], "0", "{after}");
    assert_eq!(after[2]["disabled"], true, "{after}");
}

#[test]
fn hyprland_monitors_mirror_each_other_after_quitting_as_they_did_before() {
    // DP-2 is listed before the monitor it mirrors.
    for (x_of_poster, leaving) in [
        (640, Leaving::Mirror),
        (640, Leaving::PosterMode),
        (640, Leaving::Crash),
        (0, Leaving::Mirror),
        (0, Leaving::PosterMode),
    ] {
        let compositor = MockCompositor::start(true, &THREE);
        let mut env = compositor.env("Hyprland");
        let mut monitors = [
            hypr_monitor(0, "eDP-1", 0),
            hypr_monitor(1, "DP-2", x_of_poster),
            hypr_monitor(2, "DP-1", 640),
        ];
        let source = if x_of_poster == 0 { "0" } else { "2" };
        monitors[1]["mirrorOf"] = source.into();
        let before = json!(monitors);
        let state = classic_hyprland(compositor.dir.path(), before.clone());
        env.set("HYPRLAND_INSTANCE_SIGNATURE", Some("classic"));

        let mut daemon = Daemon::start(&compositor, "");
        daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        let mirrored = state.lock().unwrap().clone();
        let sources = [&mirrored[1]["mirrorOf"], &mirrored[2]["mirrorOf"]];
        assert_eq!(sources, ["0", "0"]);
        daemon.leave_mirror(&compositor, leaving);
        let mut after = state.lock().unwrap().clone();
        if after[2]["mirrorOf"] == "1" {
            // Which of the two showed the other is not recorded.
            after[1]["mirrorOf"] = "2".into();
            after[2]["mirrorOf"] = "none".into();
        }
        // The position of a monitor that shows another one means nothing.
        let place = |m: &Value| match m["mirrorOf"].as_str() {
            Some("none") => format!("at {}", m["x"]),
            source => format!("shows {source:?}"),
        };
        let places = |layout: &Value| [0, 1, 2].map(|at| place(&layout[at]));
        assert_eq!(places(&after), places(&before));
    }
}

/// Hyprland takes the `wl_output` of a mirrored monitor away, so no curtain can be put on it. It
/// shows the one of the monitor it mirrors.
#[test]
fn hyprland_curtain_of_a_pair_counts_for_both_monitors() {
    let compositor = MockCompositor::start(true, &MAIN_AND_ONE_OF_A_PAIR);
    let mut env = compositor.env("Hyprland");
    let mut monitors = [
        hypr_monitor(0, "eDP-1", 0),
        hypr_monitor(1, "DP-1", 640),
        hypr_monitor(2, "DP-2", 640),
    ];
    monitors[2]["mirrorOf"] = "1".into();
    classic_hyprland(compositor.dir.path(), json!(monitors));
    env.set("HYPRLAND_INSTANCE_SIGNATURE", Some("classic"));

    let mut daemon = Daemon::connect(&compositor, "");
    let artwork = daemon.start_and_compose_artwork();
    daemon.ctrl.apply_composed_poster(artwork).unwrap();
    assert_eq!(daemon.curtains(), ["DP-1"]);
    daemon.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(daemon.ctrl.poster_request_result(), Ok(()));
    assert_eq!(daemon.poster_error(), None);
}

#[test]
fn hyprland_monitor_keeps_its_colour_settings_through_the_mirror() {
    let compositor = MockCompositor::start(true, &POSTER_ON_LEFT);
    let mut env = compositor.env("Hyprland");
    let mut monitors = [hypr_monitor(0, "DP-1", 0), hypr_monitor(1, "DP-2", 640)];
    monitors[1]["colorManagementPreset"] = "hdr".into();
    monitors[1]["sdrBrightness"] = 1.4.into();
    monitors[1]["sdrSaturation"] = 0.9.into();
    monitors[1]["vrr"] = true.into();
    let before = json!(monitors);
    let state = classic_hyprland(compositor.dir.path(), before.clone());
    env.set("HYPRLAND_INSTANCE_SIGNATURE", Some("classic"));

    let mut daemon = Daemon::start(&compositor, "");
    daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
    assert_eq!(state.lock().unwrap()[1]["mirrorOf"], "0");
    daemon.ctrl.set_mode(RequestedMode::Poster).unwrap();
    assert_eq!(*state.lock().unwrap(), before);
}

// ---------------------------------------------------------------------------
// GNOME
// ---------------------------------------------------------------------------

/// The CLI and the daemon call these from inside the Tokio runtime, where blocking D-Bus calls panic
/// (and abort the release build).
#[tokio::test]
async fn gnome_calls_work_inside_the_tokio_runtime() {
    let _env = Env::new(&[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")]);
    assert!(!has_mutter_display_config());
    assert!(!has_gnome_curtain_extension());
    assert!(fetch_mutter_state().is_err());
    assert!(GnomeCurtainClient::connect().is_err());
}

fn mutter_mode(width: i32, height: i32, current: bool) -> MutterModeInfo {
    MutterModeInfo {
        id: format!("{width}x{height}@60"),
        width,
        height,
        refresh_hz: 60.0,
        is_current: current,
        is_preferred: false,
        preferred_scale: 1.0,
        supported_scales: vec![1.0, 1.5, 2.0],
    }
}

fn mutter_logical(x: i32, scale: f64, transform: u32, connectors: &[&str]) -> MutterLogicalMonitor {
    MutterLogicalMonitor {
        x,
        y: 0,
        scale,
        transform,
        primary: connectors[0] == "DP-1",
        connectors: connectors.iter().map(|c| c.to_string()).collect(),
    }
}

/// DP-1 with 1920x1080 and HDMI-1 with 3840x2160, rotated and at scale 2, or both mirrored.
fn mutter_state(mirrored: bool) -> MutterDisplayState {
    MutterDisplayState {
        monitors: vec![
            MutterPhysicalMonitor {
                connector: "DP-1".into(),
                modes: vec![mutter_mode(1920, 1080, true)],
                ..Default::default()
            },
            MutterPhysicalMonitor {
                connector: "HDMI-1".into(),
                modes: vec![
                    mutter_mode(3840, 2160, !mirrored),
                    mutter_mode(1920, 1080, mirrored),
                ],
                color_mode: Some(1),
                rgb_range: Some(2),
                underscanning: true,
            },
        ],
        logical_monitors: if mirrored {
            vec![mutter_logical(0, 1.0, 0, &["DP-1", "HDMI-1"])]
        } else {
            vec![
                mutter_logical(0, 1.0, 0, &["DP-1"]),
                mutter_logical(1920, 2.0, 1, &["HDMI-1"]),
            ]
        },
        ..Default::default()
    }
}

#[test]
fn gnome_gets_scale_rotation_and_monitor_settings_back_after_mirroring() {
    for physical_layout in [false, true] {
        let before = MutterDisplayState {
            physical_layout,
            ..mutter_state(false)
        };
        let mirrored = MutterDisplayState {
            physical_layout,
            ..mutter_state(true)
        };
        let extended = convert_mutter_state_to_topology(&before);
        let plan = plan_of(&extended);
        assert_eq!(plan.outputs[1].rotation, ROTATION_90_BIT);

        let config =
            plan_mutter_config(&mirrored, &extended, &plan, false, &before.own_scales()).unwrap();
        assert_eq!(config.len(), 2);
        let (x, _, scale, transform, primary, members) = &config[1];
        assert_eq!((*x, *scale, *transform, *primary), (1920, 2.0, 1, false));
        assert_eq!(members[0].1, "3840x2160@60");
        let mut settings: Vec<&str> = members[0].2.keys().copied().collect();
        settings.sort_unstable();
        assert_eq!(settings, ["color-mode", "rgb-range", "underscanning"]);
    }
}

#[test]
fn gnome_mirror_of_the_user_gets_its_refresh_rate_back() {
    let faster = |current: bool| MutterModeInfo {
        id: "1920x1080@144".into(),
        refresh_hz: 144.0,
        ..mutter_mode(1920, 1080, current)
    };
    let mut before = mutter_state(true);
    let mut now = mutter_state(false);
    now.monitors[0].modes[0].is_current = false;
    for (state, current) in [(&mut before, false), (&mut now, true)] {
        state.monitors[0].modes.push(faster(current));
        state.monitors[1].modes.push(faster(false));
    }
    let topology = convert_mutter_state_to_topology(&before);
    let plan = plan_of(&topology);
    let config = plan_mutter_config(&now, &topology, &plan, false, &before.own_scales()).unwrap();
    assert_eq!(config.len(), 1);
    let modes: Vec<&str> = config[0].5.iter().map(|m| m.1.as_str()).collect();
    assert_eq!(modes, ["1920x1080@60", "1920x1080@60"]);
}

#[test]
fn gnome_mirroring_is_planned_or_refused_before_anything_changes() {
    let mut state = mutter_state(false);
    let topology = convert_mutter_state_to_topology(&state);
    let plan = moved(&topology, "HDMI-1", 0, 0);
    let config = plan_mutter_config(&state, &topology, &plan, true, &HashMap::new()).unwrap();
    assert_eq!(config.len(), 1);
    let modes: Vec<&str> = config[0].5.iter().map(|m| m.1.as_str()).collect();
    assert_eq!(modes, ["1920x1080@60", "1920x1080@60"]);

    // The poster monitor was on the left. Mutter refuses layouts that do not start at 0,0.
    let mut on_right = moved(&topology, "HDMI-1", 1920, 0);
    on_right.outputs[0].x = 1920;
    let config = plan_mutter_config(&state, &topology, &on_right, true, &HashMap::new()).unwrap();
    assert_eq!((config[0].0, config[0].1), (0, 0));

    state.monitors[1].modes.pop();
    let error = plan_mutter_config(&state, &topology, &plan, true, &HashMap::new())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("DP-1 and HDMI-1") && error.contains("no resolution in common"),
        "{error}"
    );
}

// ---------------------------------------------------------------------------
// A GNOME session: display configuration and curtain extension on a private bus
// ---------------------------------------------------------------------------

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

type Props = HashMap<String, OwnedValue>;
type MonitorName = (String, String, String, String);
type GnomeMode = (String, i32, i32, f64, f64, Vec<f64>, Props);
type GnomeMonitor = (MonitorName, Vec<GnomeMode>, Props);
type GnomeLogical = (i32, i32, f64, u32, bool, Vec<MonitorName>, Props);
type WantedLogical = (i32, i32, f64, u32, bool, Vec<(String, String, Props)>);

/// One logical monitor: position, scale, whether it is the primary one, and its connectors.
#[derive(Clone, Debug, PartialEq)]
struct Area {
    x: i32,
    scale: f64,
    primary: bool,
    connectors: Vec<String>,
}

fn area(x: i32, scale: f64, primary: bool, connectors: &[&str]) -> Area {
    Area {
        x,
        scale,
        primary,
        connectors: connectors.iter().map(|c| c.to_string()).collect(),
    }
}

#[derive(Default)]
struct GnomeState {
    layout: Vec<Area>,
    /// Current mode by connector: 640x360 unless it is listed here with 320x180.
    small: BTreeSet<String>,
    /// Whether there is a third monitor, `DP-3`.
    third: bool,
    /// Without fractional scaling the desktop is measured in physical pixels.
    physical: bool,
    preferred_scale: f64,
    broken: bool,
    extension_version: String,
    /// Connector the extension fails to cover.
    refused: Option<String>,
    /// Curtains by the bus name of their owner.
    curtains: BTreeSet<(String, String)>,
    /// Connector and picture of every request for a curtain.
    requests: Vec<(String, String)>,
    /// When the layout was read last.
    read: Option<Instant>,
}

#[derive(Clone)]
struct FakeMutter(Arc<Mutex<GnomeState>>);

#[zbus::interface(name = "org.gnome.Mutter.DisplayConfig")]
impl FakeMutter {
    #[allow(clippy::type_complexity)]
    fn get_current_state(
        &self,
    ) -> zbus::fdo::Result<(u32, Vec<GnomeMonitor>, Vec<GnomeLogical>, Props)> {
        let mut state = self.0.lock().unwrap();
        state.read = Some(Instant::now());
        if state.broken {
            return Err(zbus::fdo::Error::Failed("no display configuration".into()));
        }
        let name = |c: &str| (c.to_string(), String::new(), String::new(), String::new());
        let flag = |key: &str| (key.to_string(), OwnedValue::from(true));
        let connectors = ["DP-1", "HDMI-1", "DP-3"].into_iter();
        let monitors = connectors.take(if state.third { 3 } else { 2 });
        let monitors = monitors.map(|connector| {
            let small = state.small.contains(connector);
            let mode = |width: i32, height: i32, current: bool| {
                let mut props: Props = current.then(|| flag("is-current")).into_iter().collect();
                props.extend((width == 640).then(|| flag("is-preferred")));
                let id = format!("{width}x{height}");
                let preferred = if width == 640 {
                    state.preferred_scale
                } else {
                    1.0
                };
                (
                    id,
                    width,
                    height,
                    60.0,
                    preferred,
                    vec![1.0, 2.0, 3.0],
                    props,
                )
            };
            let modes = vec![mode(640, 360, !small), mode(320, 180, small)];
            (name(connector), modes, Props::new())
        });
        let logical = |a: &Area| {
            let members = a.connectors.iter().map(|c| name(c)).collect();
            (a.x, 0, a.scale, 0, a.primary, members, Props::new())
        };
        let layout_mode = if state.physical { 2u32 } else { 1u32 };
        Ok((
            1,
            monitors.collect(),
            state.layout.iter().map(logical).collect(),
            HashMap::from([("layout-mode".to_string(), OwnedValue::from(layout_mode))]),
        ))
    }

    fn apply_monitors_config(
        &self,
        _serial: u32,
        _method: u32,
        wanted: Vec<WantedLogical>,
        _props: Props,
    ) {
        let mut state = self.0.lock().unwrap();
        let members = || wanted.iter().flat_map(|lm| &lm.5);
        state.small = members()
            .filter(|(_, mode, _)| mode == "320x180")
            .map(|(connector, _, _)| connector.clone())
            .collect();
        let layout = wanted
            .iter()
            .map(|(x, _, scale, _, primary, members)| Area {
                x: *x,
                scale: *scale,
                primary: *primary,
                connectors: members.iter().map(|m| m.0.clone()).collect(),
            });
        let layout = layout.collect();
        state.show(layout);
    }
}

impl GnomeState {
    /// Like GNOME Shell with the extension: a curtain whose monitor became the primary one is gone.
    fn show(&mut self, layout: Vec<Area>) {
        let covered = |c: &str| layout.iter().any(|a| !a.primary && a.connectors[0] == c);
        self.curtains.retain(|(_, connector)| covered(connector));
        self.layout = layout;
    }

    fn scales(&self) -> Vec<(String, f64)> {
        let areas = self.layout.iter();
        areas.map(|a| (a.connectors.join("+"), a.scale)).collect()
    }
}

#[derive(Clone)]
struct FakeExtension(Arc<Mutex<GnomeState>>);

#[zbus::interface(name = "tr.perdeon.GnomeCurtain")]
impl FakeExtension {
    fn ping(&self) -> String {
        self.0.lock().unwrap().extension_version.clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn set_curtain(
        &self,
        connector: String,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
        _color: String,
        image: String,
        _strict: bool,
        #[zbus(header)] call: Header<'_>,
    ) -> bool {
        let mut state = self.0.lock().unwrap();
        state.requests.push((connector.clone(), image));
        if state.refused.as_ref() == Some(&connector) {
            return false;
        }
        state.curtains.insert((sender(&call), connector));
        true
    }

    fn clear_curtains(&self, #[zbus(header)] call: Header<'_>) -> bool {
        let mut state = self.0.lock().unwrap();
        state.curtains.retain(|(owner, _)| *owner != sender(&call));
        true
    }

    fn active_connectors(&self, #[zbus(header)] call: Header<'_>) -> Vec<String> {
        let state = self.0.lock().unwrap();
        let own = state.curtains.iter().filter(|c| c.0 == sender(&call));
        own.map(|(_, connector)| connector.clone()).collect()
    }
}

fn sender(call: &Header<'_>) -> String {
    call.sender().map(ToString::to_string).unwrap_or_default()
}

/// DP-1 and HDMI-1 with 640x360 each, in a GNOME session with the curtain extension.
struct FakeGnome {
    compositor: MockCompositor,
    address: String,
    state: Arc<Mutex<GnomeState>>,
    _services: zbus::blocking::Connection,
    _bus: ChildGuard,
}

impl FakeGnome {
    fn start(layout: Vec<Area>) -> Self {
        let environment = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let mut bus = ChildGuard(
            Command::new("dbus-daemon") // found through PATH, which other tests replace
                .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("dbus-daemon is needed for this test"),
        );
        drop(environment);
        let mut address = String::new();
        BufReader::new(bus.0.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_string();
        let state = Arc::new(Mutex::new(GnomeState {
            layout,
            preferred_scale: 1.0,
            extension_version: GNOME_CURTAIN_VERSION.into(),
            ..Default::default()
        }));
        let services = zbus::blocking::connection::Builder::address(address.as_str())
            .unwrap()
            .serve_at(
                "/org/gnome/Mutter/DisplayConfig",
                FakeMutter(Arc::clone(&state)),
            )
            .unwrap()
            .serve_at(
                "/tr/perdeon/GnomeCurtain",
                FakeExtension(Arc::clone(&state)),
            )
            .unwrap()
            .name("org.gnome.Mutter.DisplayConfig")
            .unwrap()
            .name("tr.perdeon.GnomeCurtain")
            .unwrap()
            .build()
            .unwrap();
        // Wayland itself does not tell which monitor is the primary one.
        let places = [
            ("DP-1", Rect::new(0, 0, 640, 360)),
            ("HDMI-1", Rect::new(640, 0, 640, 360)),
        ];
        Self {
            compositor: MockCompositor::start(false, &places),
            address,
            state,
            _services: services,
            _bus: bus,
        }
    }

    fn env(&self) -> Env {
        let mut env = self.compositor.env("GNOME");
        env.set("DBUS_SESSION_BUS_ADDRESS", Some(&self.address));
        env
    }

    fn state(&self) -> MutexGuard<'_, GnomeState> {
        self.state.lock().unwrap()
    }
}

#[test]
fn gnome_scales_survive_a_crash_while_mirrored() {
    for physical in [true, false] {
        let left = if physical { 640 } else { 320 };
        let before = vec![
            area(0, 2.0, true, &["DP-1"]),
            area(left, 3.0, false, &["HDMI-1"]),
        ];
        let gnome = FakeGnome::start(before.clone());
        gnome.state().physical = physical;
        let _env = gnome.env();
        let mut daemon = Daemon::start(&gnome.compositor, "");
        daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        assert_eq!(gnome.state().scales(), [("DP-1+HDMI-1".to_string(), 2.0)]);
        drop(daemon); // killed: nothing is put back

        let mut daemon = Daemon::start(&gnome.compositor, "");
        assert_eq!(gnome.state().layout, before, "physical layout: {physical}");
        daemon.ctrl.shutdown();
        assert_eq!(gnome.state().layout, before, "physical layout: {physical}");
    }
}

#[test]
fn gnome_mirror_of_the_user_comes_back_with_its_own_mode_and_scale() {
    for (physical, small, scale) in [
        (true, false, 2.0),
        (false, false, 2.0),
        (true, true, 1.0),
        (false, true, 1.0),
    ] {
        let mirrored = vec![area(0, scale, true, &["DP-1", "HDMI-1"])];
        let gnome = FakeGnome::start(mirrored.clone());
        {
            let mut state = gnome.state();
            (state.physical, state.preferred_scale) = (physical, 3.0);
            if small {
                state.small = ["DP-1", "HDMI-1"].map(String::from).into();
            }
        }
        let modes = gnome.state().small.clone();
        let _env = gnome.env();
        let case = format!("physical layout: {physical}, small mode: {small}");
        let daemon = Daemon::start(&gnome.compositor, "");
        assert_eq!(gnome.state().layout.len(), 2, "{case}");
        drop(daemon); // a crash in between does not matter

        let mut daemon = Daemon::start(&gnome.compositor, "");
        daemon.ctrl.shutdown();
        assert_eq!(gnome.state().layout, mirrored, "{case}");
        assert_eq!(gnome.state().small, modes, "{case}");
    }
}

#[test]
fn gnome_monitors_mirror_each_other_after_quitting_as_they_did_before() {
    let two_posters = |left| {
        vec![
            area(0, 2.0, true, &["DP-1"]),
            area(left, 3.0, false, &["HDMI-1", "DP-3"]),
        ]
    };
    let main_and_one = |left| {
        vec![
            area(0, 2.0, true, &["DP-1", "HDMI-1"]),
            area(left, 3.0, false, &["DP-3"]),
        ]
    };
    for (physical, leaving, before) in [
        (true, Leaving::Mirror, two_posters(640)),
        (true, Leaving::PosterMode, two_posters(640)),
        (false, Leaving::Crash, two_posters(320)),
        (true, Leaving::Mirror, main_and_one(640)),
        (false, Leaving::PosterMode, main_and_one(320)),
    ] {
        let gnome = FakeGnome::start(before.clone());
        {
            let mut state = gnome.state();
            (state.physical, state.third) = (physical, true);
        }
        let _env = gnome.env();
        let mut daemon = Daemon::start(&gnome.compositor, "");
        daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        assert_eq!(gnome.state().layout.len(), 1);
        daemon.leave_mirror(&gnome.compositor, leaving);
        assert_eq!(gnome.state().layout, before, "physical layout: {physical}");
    }
}

/// The poster monitor is on the left and HDMI-1 is the main monitor of the user.
fn gnome_poster_on_left() -> Vec<Area> {
    vec![
        area(0, 1.0, false, &["DP-1"]),
        area(640, 1.0, true, &["HDMI-1"]),
    ]
}

#[test]
fn gnome_main_monitor_stays_free_while_the_layout_cannot_be_read() {
    let gnome = FakeGnome::start(gnome_poster_on_left());
    let _env = gnome.env();
    let mut daemon = Daemon::start(&gnome.compositor, "");
    assert_eq!(daemon.curtains(), ["DP-1"]);
    gnome.state().broken = true;
    assert!(daemon.ctrl.on_topology_changed().is_err());
    assert_eq!(daemon.curtains(), ["DP-1"]);
    drop(daemon);

    let mut daemon = Daemon::connect(&gnome.compositor, "");
    assert!(daemon.startup().is_err());
    let requests = &gnome.state().requests;
    assert!(requests.iter().all(|r| r.0 == "DP-1"), "{requests:?}");
}

#[test]
fn gnome_curtain_that_the_shell_did_not_place_is_reported() {
    let gnome = FakeGnome::start(gnome_poster_on_left());
    gnome.state().refused = Some("DP-1".into());
    let _env = gnome.env();
    let mut daemon = Daemon::start(&gnome.compositor, "");
    daemon.ctrl.set_mode(RequestedMode::Poster).unwrap();
    let error = daemon.ctrl.poster_request_result().unwrap_err();
    assert!(error.contains("DP-1"), "{error}");
    assert_eq!(daemon.poster_error(), Some(error));

    gnome.state().refused = None;
    daemon.ctrl.check_artwork_reload(false).unwrap();
    assert_eq!(daemon.ctrl.poster_request_result(), Ok(()));
    assert_eq!(daemon.curtains(), ["DP-1"]);
}

#[test]
fn gnome_monitor_that_cannot_be_covered_does_not_cost_the_others_their_picture() {
    let gnome = FakeGnome::start(vec![
        area(0, 1.0, true, &["DP-1"]),
        area(640, 1.0, false, &["HDMI-1"]),
        area(1280, 1.0, false, &["DP-3"]),
    ]);
    {
        let mut state = gnome.state();
        (state.physical, state.third) = (true, true);
        state.refused = Some("HDMI-1".into());
    }
    let _env = gnome.env();
    let mut daemon = Daemon::connect(&gnome.compositor, "");
    daemon.ctrl.set_nonblocking_artwork(true);
    daemon.startup().unwrap();
    let pictures = || {
        let state = gnome.state();
        let drawn = |r: &&(String, String)| r.0 == "DP-3" && !r.1.is_empty();
        state.requests.iter().filter(drawn).count()
    };
    assert_eq!(pictures(), 0, "composing held up the daemon");
    // The daemon looks every two seconds.
    let error_when = |daemon: &mut Daemon, done: &dyn Fn(&str) -> bool| {
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));
            assert!(daemon.ctrl.check_artwork_reload(false).is_err());
            let error = daemon.poster_error().unwrap();
            if done(&error) {
                return error;
            }
        }
        panic!("still {:?}", daemon.poster_error());
    };
    let error = error_when(&mut daemon, &|_| pictures() == 1);
    assert!(
        error.contains("HDMI-1") && !error.contains("DP-3"),
        "{error}"
    );

    // A picture that cannot be drawn is a second problem, and is drawn once it has been repaired.
    let picture = gnome.compositor.dir.path().join("poster.png");
    std::fs::write(&picture, "damaged").unwrap();
    let config = Config::parse_str(&format!("[poster]\nbackground = {picture:?}\n")).unwrap();
    assert_eq!(daemon.ctrl.reload_config(config), None);
    error_when(&mut daemon, &|error| {
        error.contains("HDMI-1") && error.contains("poster.png")
    });
    image::RgbaImage::new(64, 36).save(&picture).unwrap();
    error_when(&mut daemon, &|error| {
        pictures() == 2 && !error.contains("poster.png")
    });
}

/// GNOME Shell keeps pictures in memory. It notices that one has changed only while a curtain shows it
/// and while the folder is there, and goes on showing the old one otherwise.
#[test]
fn gnome_is_told_about_a_changed_picture_once_its_curtain_is_up() {
    let gnome = FakeGnome::start(gnome_poster_on_left());
    let _env = gnome.env();
    let mut daemon = Daemon::start(&gnome.compositor, "");
    let picture = PathBuf::from(&gnome.state().requests.last().unwrap().1);
    let folder = picture.parent().unwrap();
    let file = || std::fs::metadata(&picture).unwrap().ino();
    // How often the checks after a change write the picture again. They come every two seconds, or
    // at once after a change of the monitors.
    let written_again = |daemon: &mut Daemon, change: &dyn Fn(&mut Daemon)| {
        let start = Instant::now();
        change(daemon);
        let mut times = 0;
        for wait in [0, 600, 0] {
            thread::sleep(Duration::from_millis(wait));
            let before = file();
            daemon.ctrl.check_artwork_reload(false).unwrap();
            if file() != before {
                times += 1;
                let waited = start.elapsed();
                assert!(waited >= Duration::from_millis(500), "after {waited:?}");
            }
        }
        times
    };
    let hide_and_show = |daemon: &mut Daemon| {
        daemon.ctrl.set_mode(RequestedMode::Mirror).unwrap();
        assert!(!picture.exists());
        assert!(
            folder.is_dir(),
            "GNOME Shell takes seconds to find it again"
        );
        daemon.ctrl.set_mode(RequestedMode::Poster).unwrap();
    };
    let paint = |daemon: &mut Daemon, color: &str| {
        let config = format!("[poster]\nbackground = \"\"\nbackground_color = \"{color}\"\n");
        let config = Config::parse_str(&config).unwrap();
        assert_eq!(daemon.ctrl.reload_config(config), None);
    };
    assert_eq!(written_again(&mut daemon, &|_| ()), 0, "the first one");
    assert_eq!(written_again(&mut daemon, &hide_and_show), 0, "the same");
    let changed = |daemon: &mut Daemon| paint(daemon, "#204060");
    assert_eq!(written_again(&mut daemon, &changed), 1);
    // Hidden before the next check, it still has to be written again.
    let changed_and_hidden = |daemon: &mut Daemon| {
        paint(daemon, "#604020");
        hide_and_show(daemon);
    };
    assert_eq!(written_again(&mut daemon, &changed_and_hidden), 1);

    assert!(daemon.ctrl.shutdown());
    assert!(!folder.exists(), "nothing stays behind after the quit");
}

/// The user copies the extension by hand, and GNOME keeps the old one until the next login.
#[test]
fn gnome_extension_older_than_the_program_still_works_and_is_pointed_out() {
    let source =
        include_str!("../contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev/extension.js");
    assert!(source.contains(&format!("EXT_VERSION = '{GNOME_CURTAIN_VERSION}'")));
    assert!(["1.0", "1.1", "1.2", "1.3", "1.3.1", "?"]
        .iter()
        .all(|v| is_outdated_curtain_extension(v)));
    assert!(!["1.4", "1.4.1", "1.10", "2.0"]
        .iter()
        .any(|v| is_outdated_curtain_extension(v)));

    let gnome = FakeGnome::start(gnome_poster_on_left());
    gnome.state().extension_version = "1.1".into();
    let _env = gnome.env();
    assert_eq!(Daemon::start(&gnome.compositor, "").curtains(), ["DP-1"]);
    let version = gnome_curtain_extension_version();
    assert_eq!(version.as_deref(), Some("1.1"));
    let probe = CapabilityProbe {
        has_gnome_curtain_ext: true,
        outdated_gnome_curtain_ext: version,
        ..Default::default()
    };
    let server = DisplayServerKind::WaylandMutter;
    let poster =
        build_capabilities_with_probe(server, "GNOME".into(), &probe, vec![]).poster_surface;
    assert_eq!(poster.state, CapabilityState::Degraded);
    assert!(poster.detail.contains("1.1"), "{}", poster.detail);
    assert!(poster.action_hint.unwrap().contains("sign out"));
}

#[test]
fn gnome_pictures_of_another_running_instance_are_left_alone() {
    let gnome = FakeGnome::start(gnome_poster_on_left());
    let _env = gnome.env();
    let pictures = gnome.compositor.dir.path().join("perdeon/gnome-curtains");
    let picture_of = |pid: u32| {
        let dir = pictures.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let picture = dir.join("curtain-DP-1.png");
        std::fs::write(&picture, "").unwrap();
        picture
    };
    let running = picture_of(std::os::unix::process::parent_id());
    // Earlier versions share one directory.
    let of_older_version = pictures.join("curtain-DP-1.png");
    std::fs::write(&of_older_version, "").unwrap();
    let mut gone = Command::new("true").spawn().unwrap();
    let crashed = picture_of(gone.id());
    gone.wait().unwrap();

    let mut daemon = Daemon::start(&gnome.compositor, "");
    let own = PathBuf::from(&gnome.state().requests.last().unwrap().1);
    assert!(own.is_file(), "{}", own.display());
    daemon.ctrl.shutdown();
    assert!(!own.exists());
    assert!(running.is_file(), "it still belongs to a running Perdeon");
    assert!(of_older_version.is_file(), "and so may this one");
    assert!(!crashed.exists(), "nobody else removes it");
}

#[test]
fn gnome_artwork_that_is_ready_after_the_user_mirrored_waits() {
    let gnome = FakeGnome::start(gnome_poster_on_left());
    let _env = gnome.env();
    let mut daemon = Daemon::connect(&gnome.compositor, "");
    let artwork = daemon.start_and_compose_artwork();
    let mirrored = vec![area(0, 1.0, true, &["DP-1", "HDMI-1"])];
    {
        let mut state = gnome.state();
        state.requests.clear();
        state.show(mirrored);
    }
    daemon.ctrl.apply_composed_poster(artwork).unwrap();
    assert_eq!(gnome.state().requests, [], "it may be the main monitor");

    gnome.state().show(gnome_poster_on_left());
    daemon.ctrl.check_artwork_reload(false).unwrap();
    let state = gnome.state();
    assert!(state.requests.last().is_some_and(|r| !r.1.is_empty()));
}

/// The extension drops the curtain when the user mirrors the displays. The daemon must look at the
/// layout before it repairs the curtain, because that output now shows the main monitor.
#[test]
fn gnome_daemon_does_not_cover_the_main_monitor_when_the_user_mirrors() {
    let gnome = FakeGnome::start(vec![
        area(0, 1.0, true, &["DP-1"]),
        area(640, 1.0, false, &["HDMI-1"]),
    ]);
    let dir = gnome.compositor.dir.path().to_path_buf();
    let config = dir.join("config.toml");
    std::fs::write(&config, "[poster]\nbackground = \"\"\n").unwrap();
    let daemon = Command::new(env!("CARGO_BIN_EXE_perdeon"))
        .args(["daemon", "--config"])
        .arg(&config)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &dir)
        .env("XDG_RUNTIME_DIR", &dir)
        .env("PERDEON_STATE_DIR", dir.join("state"))
        .env("WAYLAND_DISPLAY", MockCompositor::SOCKET)
        .env("XDG_SESSION_TYPE", "wayland")
        .env("XDG_CURRENT_DESKTOP", "GNOME")
        .env("DBUS_SESSION_BUS_ADDRESS", &gnome.address)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let _daemon = ChildGuard(daemon.unwrap());
    let wait_for = |what: &str, done: &dyn Fn(&GnomeState) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&gnome.state()) {
            assert!(Instant::now() < deadline, "timed out: {what}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    let with_artwork = |s: &GnomeState| s.requests.last().is_some_and(|r| !r.1.is_empty());
    wait_for("the curtain with its artwork", &with_artwork);
    // Not between reading the layout and showing a curtain: only the extension can close that gap.
    let pause = Duration::from_millis(500);
    let is_idle = |s: &GnomeState| s.read.is_some_and(|read| read.elapsed() > pause);
    wait_for("a pause between two checks", &is_idle);

    {
        let mut state = gnome.state();
        state.requests.clear();
        state.show(vec![area(0, 1.0, true, &["DP-1", "HDMI-1"])]);
    }
    thread::sleep(Duration::from_secs(5)); // the daemon looks every two seconds
    assert_eq!(gnome.state().requests, [], "no curtain on the main monitor");

    gnome.state().show(vec![
        area(0, 1.0, true, &["DP-1"]),
        area(640, 1.0, false, &["HDMI-1"]),
    ]);
    wait_for("the curtain after the mirror", &|s| {
        s.requests.iter().any(|r| r.0 == "HDMI-1")
    });
}
