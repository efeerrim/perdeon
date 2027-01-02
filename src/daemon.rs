//! Cross-platform Perdeon daemon lifecycle.
//!
//! Runs the shared `ModeController` state machine, cross-platform local IPC server (Unix socket
//! `0600` on Linux/macOS, Named Pipe on Windows), non-blocking artwork worker (`spawn_blocking`),
//! and platform-native display/sleep/signal integrations.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::config::{Config, ConfigError};
use crate::core::backend::PendingArtworkJob;
use crate::ipc::DaemonCommand;
use crate::poster::{compose_poster, ArtworkSignature, ComposedPoster};

/// Daemon runtime options.
#[derive(Debug, Clone)]
pub struct DaemonOptions {
    pub config_path: PathBuf,
    pub no_jail: bool,
    pub state_path: Option<PathBuf>,
    pub lock_path: Option<PathBuf>,
    pub ipc_endpoint: Option<String>,
}

/// Runs the foreground daemon using the active platform backend.
pub async fn run_daemon(opts: DaemonOptions) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::run_linux_daemon(opts).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        generic::run_generic_daemon(opts).await
    }
}

/// Runs the macOS daemon with `NSApplication` (`Accessory` policy — no Dock icon) hosted on the
/// OS main thread while the Tokio event loop executes on a dedicated worker thread.
///
/// Must be called from the OS main thread BEFORE entering a Tokio runtime.
#[cfg(target_os = "macos")]
pub fn run_macos_daemon_on_main_thread(opts: DaemonOptions) -> Result<()> {
    generic::run_macos_main_thread(opts)
}

/// Not a reason to stay away: the screens may still be mirrored from before a crash. The solid colour
/// is shown until the file appears. Nothing waits for this look at the files.
fn warn_about_missing_files(config: &Config) {
    let config = config.clone();
    let _ = std::thread::Builder::new().spawn(move || {
        if let Err(err) = config.validate_files() {
            warn!(error = %err, "A poster file cannot be read; drawing without it until it appears");
        }
    });
}

/// SIGHUP takes the same way as `perdeon reload`.
fn queue_reload(cmd_tx: &mpsc::Sender<DaemonCommand>) {
    info!("SIGHUP received; reloading the configuration");
    let (reply, _) = tokio::sync::oneshot::channel();
    if cmd_tx.try_send(DaemonCommand::Reload { reply }).is_err() {
        warn!("Too many commands are waiting; the configuration was not reloaded");
    }
}

/// Reads the config that replaces `current`. An error means that `current` stays in effect. The files
/// may be on a server that does not answer, and the daemon has to go on answering its clients.
async fn load_for_reload(
    load: fn(&Path) -> Result<Config, ConfigError>,
    path: &Path,
    current: &Config,
) -> Result<Config, String> {
    const LIMIT: Duration = Duration::from_secs(3);
    let (path, current) = (path.to_path_buf(), current.clone());
    let reading = tokio::task::spawn_blocking(move || {
        let config = load(&path)?;
        config.validate_new_files(&current)?;
        Ok::<_, ConfigError>(config)
    });
    let read = match tokio::time::timeout(LIMIT, reading).await {
        Ok(Ok(read)) => read.map_err(|err| err.to_string()),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err(format!(
            "the config could not be read within {} s",
            LIMIT.as_secs()
        )),
    };
    if let Err(err) = &read {
        warn!(error = %err, "Config refused; the previous one stays in effect");
    }
    read
}

type ArtworkKey = (u16, u16, ArtworkSignature);

/// Entry in the list of pictures that are being drawn. Dropping it takes it off the list.
struct ArtworkInProgress(ArtworkKey);

impl ArtworkInProgress {
    /// `None` if the same picture is already being drawn.
    fn begin(key: ArtworkKey) -> Option<Self> {
        let mut list = Self::list();
        if list.contains(&key) {
            return None;
        }
        list.push(key.clone());
        Some(Self(key))
    }

    fn list() -> MutexGuard<'static, Vec<ArtworkKey>> {
        static LIST: Mutex<Vec<ArtworkKey>> = Mutex::new(Vec::new());
        LIST.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for ArtworkInProgress {
    fn drop(&mut self) {
        Self::list().retain(|key| *key != self.0);
    }
}

/// Draws the pictures in the background. The loops ask again every two seconds until they have a
/// picture; a job that hangs on a dead file server must not get company each time.
fn dispatch_artwork_jobs(
    jobs: Vec<PendingArtworkJob>,
    art_tx: &mpsc::Sender<Result<ComposedPoster, String>>,
) {
    for job in jobs {
        let key = (job.width, job.height, job.signature.clone());
        let Some(in_progress) = ArtworkInProgress::begin(key) else {
            continue;
        };
        let tx = art_tx.clone();
        tokio::task::spawn_blocking(move || {
            let res = compose_poster(
                u32::from(job.width),
                u32::from(job.height),
                &job.poster_cfg,
                job.signature,
            )
            .map_err(|e| e.to_string());
            drop(in_progress);
            let _ = tx.blocking_send(res);
        });
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime};

    use anyhow::{Context, Result};
    use tokio::signal::unix::{signal, Signal, SignalKind};
    use tokio::sync::{broadcast, mpsc, watch};
    use tokio::time::{self, MissedTickBehavior};
    use tracing::{debug, error, info, warn};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;

    use super::{dispatch_artwork_jobs, load_for_reload, queue_reload, warn_about_missing_files};
    use crate::config::Config;
    use crate::core::backend::DisplayBackend;
    use crate::core::capabilities::DisplayServerKind;
    use crate::core::types::RequestedMode;
    use crate::daemon::DaemonOptions;
    use crate::dbus::{broadcast_state_change, start_dbus_service};
    use crate::ipc::{start_ipc_server, DaemonCommand, IpcEvent};
    use crate::modes::ModeController;
    use crate::notify::{send_mode_notification, TrayController};
    use crate::platform::{detect_display_server, runtime_capabilities, wayland::WaylandBackend};
    use crate::poster::ComposedPoster;
    use crate::sleep::{spawn_sleep_watchers, SleepEvent};
    use crate::state::{default_lock_path, default_state_path, InstanceLock};
    use crate::triggers::{current_effective_uid, CachedProcfsScanner};
    use crate::x11::{ensure_x11_environment, X11Backend};

    enum X11Msg {
        Event(Event),
        Disconnected(String),
    }

    struct ShutdownSignals {
        term: Signal,
        int: Signal,
        hup: Signal,
    }

    impl ShutdownSignals {
        fn install() -> Result<Self> {
            Ok(Self {
                term: signal(SignalKind::terminate()).context("SIGTERM dinleyici kurulamadı")?,
                int: signal(SignalKind::interrupt()).context("SIGINT dinleyici kurulamadı")?,
                hup: signal(SignalKind::hangup()).context("SIGHUP dinleyici kurulamadı")?,
            })
        }
    }

    struct RateLimitedLogger {
        interval: Duration,
        seen: HashMap<&'static str, (Instant, u64)>,
    }

    impl RateLimitedLogger {
        fn new(interval: Duration) -> Self {
            Self {
                interval,
                seen: HashMap::new(),
            }
        }

        fn warn(&mut self, key: &'static str, msg: &str) {
            let now = Instant::now();
            match self.seen.get_mut(key) {
                Some((last, suppressed))
                    if now.saturating_duration_since(*last) < self.interval =>
                {
                    *suppressed += 1;
                }
                Some((last, suppressed)) => {
                    let count = *suppressed;
                    *last = now;
                    *suppressed = 0;
                    if count > 0 {
                        warn!(
                            category = key,
                            suppressed = count,
                            "{msg} (önceki {count} tekrar gizlendi)"
                        );
                    } else {
                        warn!(category = key, "{msg}");
                    }
                }
                None => {
                    self.seen.insert(key, (now, 0));
                    warn!(category = key, "{msg}");
                }
            }
        }

        fn clear(&mut self, key: &'static str) {
            self.seen.remove(key);
        }
    }

    fn compute_trigger_period_ms(cfg: &Config) -> u64 {
        cfg.triggers.poll_ms.min(cfg.general.poll_ms).max(50)
    }

    pub async fn run_linux_daemon(opts: DaemonOptions) -> Result<()> {
        let (server, _, _) = detect_display_server();
        match server {
            DisplayServerKind::WaylandWlroots
            | DisplayServerKind::WaylandKwin
            | DisplayServerKind::WaylandMutter
            | DisplayServerKind::WaylandCinnamon
            | DisplayServerKind::WaylandGeneric => run_linux_wayland_daemon(opts).await,
            _ => run_linux_x11_daemon(opts).await,
        }
    }

    fn load_startup_config(path: &std::path::Path) -> Result<Config> {
        let config = match Config::load_or_recover_corrupt(path)? {
            Ok(cfg) => cfg,
            Err(report) => {
                warn!(
                    original = %report.original_path.display(),
                    quarantine = %report.backup_path.display(),
                    error = %report.parse_error,
                    "Bozuk yapılandırma karantinaya alındı; kurtarılan yapılandırma ile başlatılıyor"
                );
                report.recovered_config
            }
        };
        warn_about_missing_files(&config);
        Ok(config)
    }

    async fn run_linux_wayland_daemon(opts: DaemonOptions) -> Result<()> {
        let mut config = load_startup_config(&opts.config_path)?;

        let backend = WaylandBackend::connect()?;
        let compositor_kind = backend.compositor_kind();

        let lock_path = opts.lock_path.unwrap_or_else(default_lock_path);
        let _instance_lock = InstanceLock::acquire(&lock_path)
            .with_context(|| format!("Tek örnek kilidi alınamadı: {}", lock_path.display()))?;

        let state_path = opts.state_path.unwrap_or_else(default_state_path);
        let mut controller = ModeController::new(config.clone(), backend, state_path, opts.no_jail);
        controller.set_nonblocking_artwork(true);

        let uid_filter = if config.triggers.match_current_user_only {
            current_effective_uid()
        } else {
            None
        };
        let mut scanner = CachedProcfsScanner::with_uid_filter(
            PathBuf::from("/proc"),
            Some(std::process::id()),
            uid_filter,
        );

        // Everything that can fail or end the daemon is ready before the first layout change, so no
        // early exit leaves the screens in a state nobody restores.
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<DaemonCommand>(64);
        let (event_tx, _) = broadcast::channel::<IpcEvent>(64);
        let mut signals = ShutdownSignals::install()?;
        let ipc_handle =
            start_ipc_server(opts.ipc_endpoint, cmd_tx.clone(), event_tx.clone()).await?;

        let (art_tx, mut art_rx) = mpsc::channel::<Result<ComposedPoster, String>>(16);
        controller.start_watchdog();
        if let Err(err) = controller.startup(&mut scanner, Instant::now()) {
            warn!(error = %err, "Wayland başlangıç düzeni uyarısı (döngüde yeniden denenecek)");
        }
        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);

        let dbus_conn = match start_dbus_service(
            cmd_tx.clone(),
            controller.effective_mode(),
            controller.control_mode(),
        )
        .await
        {
            Ok(c) => Some(c),
            Err(err) => {
                warn!(error = %err, "Oturum D-Bus bağlantısı kurulamadı; yerel Unix IPC ile devam ediliyor");
                None
            }
        };

        let mut tray_enabled = controller.config().ui.tray;
        let mut tray = TrayController::start(
            tray_enabled,
            cmd_tx.clone(),
            controller.effective_mode(),
            controller.chosen_mode(),
        )
        .await;

        let (sleep_tx, mut sleep_rx) = mpsc::channel::<SleepEvent>(16);
        let (sleep_cfg_tx, sleep_cfg_rx) =
            watch::channel(controller.config().general.poster_on_sleep);
        spawn_sleep_watchers(sleep_tx, dbus_conn.clone(), sleep_cfg_rx);

        let mut current_trigger_period_ms = compute_trigger_period_ms(controller.config());
        let mut trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut housekeep_tick = time::interval(Duration::from_secs(2));
        #[cfg(feature = "gui")]
        let mut updates = crate::updates::Monitor::new();
        housekeep_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut wake_reconcile_queue: VecDeque<(tokio::time::Instant, bool)> = VecDeque::new();
        let mut last_wall = SystemTime::now();
        let mut last_mono = Instant::now();
        let mut rate_log = RateLimitedLogger::new(Duration::from_secs(30));

        info!(
            version = env!("CARGO_PKG_VERSION"),
            compositor = ?compositor_kind,
            ipc = %ipc_handle.endpoint,
            mode = %controller.effective_mode(),
            "Perdeon native Wayland daemon ready"
        );

        let exit_result: Result<()> = loop {
            let next_wake_deadline = wake_reconcile_queue.front().map(|(t, _)| *t);
            let wake_reconcile_fut = async {
                match next_wake_deadline {
                    Some(deadline) => time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            };

            tokio::select! {
                biased;

                _ = signals.term.recv() => {
                    info!("SIGTERM alındı; temiz kapanış yapılıyor");
                    break Ok(());
                }
                _ = signals.int.recv() => {
                    info!("SIGINT alındı; temiz kapanış yapılıyor");
                    break Ok(());
                }
                _ = signals.hup.recv() => queue_reload(&cmd_tx),
                Some(art_res) = art_rx.recv() => {
                    match art_res {
                        Ok(composed) => {
                            if let Err(err) = controller.apply_composed_poster(composed) {
                                rate_log.warn("wl_art", &format!("Wayland poster yüzeyi güncellenemedi: {err}"));
                            } else {
                                rate_log.clear("wl_art");
                            }
                        }
                        Err(err) => rate_log.warn("wl_art_bg", &format!("Poster görseli hazırlanamadı: {err}")),
                    }
                }
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        DaemonCommand::SetMode { mode, reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.set_mode(mode);
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(mode_reply(&controller, mode));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::Toggle { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.toggle();
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    let new_mode = controller.effective_mode();
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, new_mode, controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(new_mode, controller.control_mode()));
                                    tray.update(new_mode, controller.chosen_mode()).await;
                                    if changed && new_mode != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            new_mode,
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(controller.poster_request_result().map(|()| new_mode.as_str().to_string()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::GetStatus { reply } => {
                            let st = controller.status(Instant::now());
                            let _ = reply.send(serde_json::to_string(&st).map_err(|e| e.to_string()));
                        }
                        DaemonCommand::ListDisplays { reply } => {
                            let res = controller.backend_mut().query_topology()
                                .map_err(|e| e.to_string())
                                .and_then(|t| serde_json::to_value(&t).map_err(|e| e.to_string()));
                            let _ = reply.send(res);
                        }
                        DaemonCommand::GetCapabilities { reply } => {
                            let _ = reply.send(serde_json::to_value(runtime_capabilities()).map_err(|e| e.to_string()));
                        }
                        DaemonCommand::SessionStarted { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.session_started(Instant::now());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::SessionEnded { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.session_ended(Instant::now());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::ConfirmMirror { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.confirm_mirror();
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::Reload { reply } => {
                            let res = match load_for_reload(Config::load, &opts.config_path, &config).await {
                                Ok(new_cfg) => {
                                    config = new_cfg.clone();
                                    let new_period = compute_trigger_period_ms(&new_cfg);
                                    let new_sleep_flag = new_cfg.general.poster_on_sleep;
                                    let new_tray = new_cfg.ui.tray;
                                    let new_uid_filter = if new_cfg.triggers.match_current_user_only {
                                        current_effective_uid()
                                    } else {
                                        None
                                    };
                                    let problem = controller.reload_config(new_cfg);
                                    if let Some(problem) = &problem {
                                        warn!(error = %problem, "Config reloaded, but the screens could not follow it");
                                    }
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    scanner.set_uid_filter(new_uid_filter);
                                    if new_period != current_trigger_period_ms {
                                        current_trigger_period_ms = new_period;
                                        trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
                                        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                                    }
                                    let _ = sleep_cfg_tx.send(new_sleep_flag);
                                    if new_tray != tray_enabled {
                                        tray.shutdown().await;
                                        tray_enabled = new_tray;
                                        tray = TrayController::start(
                                            tray_enabled,
                                            cmd_tx.clone(),
                                            controller.effective_mode(),
                                            controller.chosen_mode(),
                                        ).await;
                                    } else {
                                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    }
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::config_reloaded(controller.effective_mode(), controller.control_mode()));
                                    Ok(problem)
                                }
                                Err(e) => Err(e),
                            };
                            let _ = reply.send(res);
                        }
                        DaemonCommand::Quit => break Ok(()),
                    }
                }
                Some(sleep_ev) = sleep_rx.recv() => {
                    match sleep_ev {
                        SleepEvent::GoingToSleep { ack } => {
                            if let Ok(changed) = controller.on_prepare_for_sleep() {
                                dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                if changed {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                }
                            }
                            let _ = ack.send(());
                        }
                        SleepEvent::WokeUp => {
                            controller.on_resumed();
                            let now_t = tokio::time::Instant::now();
                            wake_reconcile_queue.clear();
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(500), true));
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(2000), true));
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(4500), false));
                        }
                        SleepEvent::ScreenUnlocked => {
                            let now_t = tokio::time::Instant::now();
                            if wake_reconcile_queue.is_empty() {
                                wake_reconcile_queue.push_back((now_t + Duration::from_millis(400), true));
                            }
                        }
                    }
                }
                _ = wake_reconcile_fut => {
                    if let Some((_, force_rearm_jail)) = wake_reconcile_queue.pop_front() {
                        if let Ok(changed) = controller.on_wake_resume(force_rearm_jail) {
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if changed {
                                if let Some(ref conn) = dbus_conn {
                                    broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                }
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                            }
                        }
                    }
                }
                _ = trigger_tick.tick() => {
                    let prev = controller.effective_mode();
                    let res = controller.poll_triggers(&mut scanner, Instant::now());
                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    if let Ok(true) = res {
                        if let Some(ref conn) = dbus_conn {
                            broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                        }
                        let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                        if controller.effective_mode() != prev {
                            send_mode_notification(
                                controller.config().ui.notify,
                                dbus_conn.as_ref(),
                                controller.effective_mode(),
                                controller.control_mode(),
                            ).await;
                        }
                    }
                }
                _ = housekeep_tick.tick() => {
                    #[cfg(feature = "gui")]
                    if updates.poll(controller.can_announce_updates()) {
                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                        if let Some(ready) = crate::updates::badge() {
                            crate::notify::announce_update(dbus_conn.as_ref(), ready);
                        }
                    }
                    if let Some(reason) = controller.backend().connection_lost() {
                        error!(reason = %reason, "Wayland bağlantısı koptu; servis hata ile çıkıyor");
                        break Err(anyhow::anyhow!("Wayland bağlantısı koptu: {reason}"));
                    }
                    let now_wall = SystemTime::now();
                    let now_mono = Instant::now();
                    let wall_delta = now_wall.duration_since(last_wall).unwrap_or_default();
                    let mono_delta = now_mono.saturating_duration_since(last_mono);
                    last_wall = now_wall;
                    last_mono = now_mono;
                    if wall_delta > mono_delta + Duration::from_secs(4) {
                        controller.on_resumed();
                        let now_t = tokio::time::Instant::now();
                        wake_reconcile_queue.clear();
                        wake_reconcile_queue.push_back((now_t + Duration::from_millis(400), true));
                        wake_reconcile_queue.push_back((now_t + Duration::from_millis(2200), true));
                    }

                    let state_before = (controller.effective_mode(), controller.control_mode());
                    if let Err(err) = controller.retry_startup_if_needed(&mut scanner, Instant::now()) {
                        rate_log.warn("wl_startup", &format!("Wayland başlangıç yeniden denemesi: {err}"));
                    } else {
                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    }

                    match controller.notice_layout_change() {
                        // Only repaint what is known to be where it was: after a change the same
                        // output may show the main screen.
                        Ok(false) => {
                            let _ = controller.check_artwork_reload(false);
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                        }
                        Ok(true) => {
                            rate_log.clear("wl_layout");
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            let _ = event_tx.send(IpcEvent::display_changed(
                                controller.effective_mode(),
                                controller.control_mode(),
                            ));
                        }
                        Err(err) => rate_log.warn("wl_layout", &format!("Yeni ekran düzeni uygulanamadı: {err}")),
                    }

                    // A start or a reaction that was repeated can have changed the mode.
                    let state = (controller.effective_mode(), controller.control_mode());
                    if state != state_before {
                        if let Some(ref conn) = dbus_conn {
                            broadcast_state_change(conn, state.0, state.1).await;
                        }
                        let _ = event_tx.send(IpcEvent::mode_changed(state.0, state.1));
                        tray.update(state.0, state.1).await;
                    }
                }
                _ = controller.next_video_frame() => {}
            }
        };

        ipc_handle.shutdown();
        tray.shutdown().await;
        match exit_result {
            Ok(()) => {
                controller.shutdown();
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    async fn run_linux_x11_daemon(opts: DaemonOptions) -> Result<()> {
        ensure_x11_environment()?;
        let mut config = load_startup_config(&opts.config_path)?;

        let lock_path = opts.lock_path.unwrap_or_else(default_lock_path);
        let _instance_lock = InstanceLock::acquire(&lock_path)
            .with_context(|| format!("Tek örnek kilidi alınamadı: {}", lock_path.display()))?;

        let state_path = opts.state_path.unwrap_or_else(default_state_path);
        let backend = X11Backend::connect(config.general.listen_randr)?;
        let x11_conn = backend.connection();
        let mut randr_events_enabled = backend.randr_events_enabled();

        let mut controller = ModeController::new(config.clone(), backend, state_path, opts.no_jail);
        controller.set_nonblocking_artwork(true);

        let uid_filter = if config.triggers.match_current_user_only {
            current_effective_uid()
        } else {
            None
        };
        let mut scanner = CachedProcfsScanner::with_uid_filter(
            PathBuf::from("/proc"),
            Some(std::process::id()),
            uid_filter,
        );

        // Everything that can fail or end the daemon is ready before the first layout change, so no
        // early exit leaves the screens in a state nobody restores.
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<DaemonCommand>(64);
        let (event_tx, _) = broadcast::channel::<IpcEvent>(64);
        let mut signals = ShutdownSignals::install()?;
        let ipc_handle =
            start_ipc_server(opts.ipc_endpoint, cmd_tx.clone(), event_tx.clone()).await?;

        let (art_tx, mut art_rx) = mpsc::channel::<Result<ComposedPoster, String>>(16);

        controller.start_watchdog();
        if let Err(err) = controller.startup(&mut scanner, Instant::now()) {
            warn!(error = %err, "Başlangıç ekran düzeni uygulanırken uyarı (döngüde yeniden denenecek)");
        }
        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);

        // Keep Linux D-Bus service active (Cinnamon applet & backward compatibility).
        // If session bus is unavailable, log warning and continue with local Unix IPC!
        let dbus_conn = match start_dbus_service(
            cmd_tx.clone(),
            controller.effective_mode(),
            controller.control_mode(),
        )
        .await
        {
            Ok(c) => Some(c),
            Err(err) => {
                warn!(error = %err, "Oturum D-Bus bağlantısı kurulamadı; yerel Unix IPC ile devam ediliyor");
                None
            }
        };

        let mut tray_enabled = controller.config().ui.tray;
        let mut tray = TrayController::start(
            tray_enabled,
            cmd_tx.clone(),
            controller.effective_mode(),
            controller.chosen_mode(),
        )
        .await;

        let (sleep_tx, mut sleep_rx) = mpsc::channel::<SleepEvent>(16);
        let (sleep_cfg_tx, sleep_cfg_rx) =
            watch::channel(controller.config().general.poster_on_sleep);
        spawn_sleep_watchers(sleep_tx, dbus_conn.clone(), sleep_cfg_rx);

        let (x11_tx, mut x11_rx) = mpsc::channel::<X11Msg>(128);
        let event_thread = std::thread::Builder::new()
            .name("perdeon-x11-events".into())
            .spawn(move || loop {
                match x11_conn.wait_for_event() {
                    Ok(ev) => {
                        if x11_tx.blocking_send(X11Msg::Event(ev)).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = x11_tx.blocking_send(X11Msg::Disconnected(err.to_string()));
                        break;
                    }
                }
            });
        if let Err(err) = event_thread {
            controller.shutdown();
            return Err(err).context("X11 olay dinleme iş parçacığı başlatılamadı");
        }

        let mut current_trigger_period_ms = compute_trigger_period_ms(controller.config());
        let mut trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut housekeep_tick = time::interval(Duration::from_secs(2));
        #[cfg(feature = "gui")]
        let mut updates = crate::updates::Monitor::new();
        housekeep_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut jail_poll_tick = time::interval(Duration::from_millis(20));
        jail_poll_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut randr_debounce_deadline: Option<tokio::time::Instant> = None;
        let mut wake_reconcile_queue: VecDeque<(tokio::time::Instant, bool)> = VecDeque::new();
        let mut last_wall = SystemTime::now();
        let mut last_mono = Instant::now();
        let mut rate_log = RateLimitedLogger::new(Duration::from_secs(30));

        info!(
            version = env!("CARGO_PKG_VERSION"),
            config = %opts.config_path.display(),
            ipc = %ipc_handle.endpoint,
            mode = %controller.effective_mode(),
            randr_events = randr_events_enabled,
            poster_on_sleep = controller.config().general.poster_on_sleep,
            protection_mode = ?controller.config().poster.protection_mode,
            "Perdeon arka plan servisi hazır"
        );

        let exit_result: Result<()> = loop {
            let jail_polling_active = controller.backend().needs_jail_polling();
            let debounce_fut = async {
                match randr_debounce_deadline {
                    Some(deadline) => time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            };
            let next_wake_deadline = wake_reconcile_queue.front().map(|(t, _)| *t);
            let wake_reconcile_fut = async {
                match next_wake_deadline {
                    Some(deadline) => time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            };
            let jail_poll_fut = async {
                if jail_polling_active {
                    jail_poll_tick.tick().await;
                } else {
                    std::future::pending::<()>().await;
                }
            };

            tokio::select! {
                biased;

                _ = signals.term.recv() => {
                    info!("SIGTERM alındı; temiz kapanış yapılıyor");
                    break Ok(());
                }
                _ = signals.int.recv() => {
                    info!("SIGINT alındı; temiz kapanış yapılıyor");
                    break Ok(());
                }
                _ = signals.hup.recv() => queue_reload(&cmd_tx),

                Some(art_res) = art_rx.recv() => {
                    match art_res {
                        Ok(composed) => {
                            if let Err(err) = controller.apply_composed_poster(composed) {
                                rate_log.warn("artwork_apply", &format!("Hazırlanan poster pencereye uygulanamadı: {err}"));
                            } else {
                                rate_log.clear("artwork_apply");
                            }
                        }
                        Err(err) => {
                            rate_log.warn("artwork_compose", &format!("Arka plan poster çizimi başarısız: {err}"));
                        }
                    }
                }

                Some(xmsg) = x11_rx.recv() => {
                    match xmsg {
                        X11Msg::Disconnected(reason) => {
                            error!(reason = %reason, "X11 bağlantısı koptu; servis hata ile çıkıyor");
                            break Err(anyhow::anyhow!("X11 bağlantısı koptu: {reason}"));
                        }
                        X11Msg::Event(ev) => {
                            match &ev {
                                Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                                    debug!("RandR değişiklik olayı alındı; yeniden uygulama zamanlanıyor");
                                    randr_debounce_deadline = Some(tokio::time::Instant::now() + Duration::from_millis(150));
                                }
                                _ => {
                                    controller.backend_mut().handle_window_event(&ev);
                                }
                            }
                        }
                    }
                }

                _ = debounce_fut => {
                    randr_debounce_deadline = None;
                    if let Err(err) = controller.on_topology_changed() {
                        rate_log.warn("randr", &format!("RandR sonrası düzen uygulanamadı: {err}"));
                    } else {
                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                        rate_log.clear("randr");
                        if let Some(ref conn) = dbus_conn {
                            broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                        }
                        let _ = event_tx.send(IpcEvent::display_changed(controller.effective_mode(), controller.control_mode()));
                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                    }
                }

                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        DaemonCommand::SetMode { mode, reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.set_mode(mode);
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    let _ = reply.send(mode_reply(&controller, mode));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                }
                                Err(err) => {
                                    warn!(error = %err, "SetMode başarısız");
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::Toggle { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.toggle();
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    let new_mode = controller.effective_mode();
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, new_mode, controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(new_mode, controller.control_mode()));
                                    let _ = reply.send(controller.poster_request_result().map(|()| new_mode.as_str().to_string()));
                                    tray.update(new_mode, controller.chosen_mode()).await;
                                    if changed && new_mode != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            new_mode,
                                            controller.control_mode(),
                                        ).await;
                                    }
                                }
                                Err(err) => {
                                    warn!(error = %err, "Toggle başarısız");
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::GetStatus { reply } => {
                            let status = controller.status(Instant::now());
                            let res = serde_json::to_string(&status).map_err(|e| e.to_string());
                            let _ = reply.send(res);
                        }
                        DaemonCommand::ListDisplays { reply } => {
                            let res = controller
                                .backend_mut()
                                .query_topology()
                                .map_err(|e| e.to_string())
                                .and_then(|t| serde_json::to_value(&t).map_err(|e| e.to_string()));
                            let _ = reply.send(res);
                        }
                        DaemonCommand::GetCapabilities { reply } => {
                            let caps = runtime_capabilities();
                            let res = serde_json::to_value(&caps).map_err(|e| e.to_string());
                            let _ = reply.send(res);
                        }
                        DaemonCommand::SessionStarted { reply } => {
                            let prev = controller.effective_mode();
                            match controller.session_started(Instant::now()) {
                                Ok(changed) => {
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::SessionEnded { reply } => {
                            let prev = controller.effective_mode();
                            match controller.session_ended(Instant::now()) {
                                Ok(changed) => {
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::ConfirmMirror { reply } => {
                            let prev = controller.effective_mode();
                            let res = controller.confirm_mirror();
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            match res {
                                Ok(changed) => {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    if changed && controller.effective_mode() != prev {
                                        send_mode_notification(
                                            controller.config().ui.notify,
                                            dbus_conn.as_ref(),
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ).await;
                                    }
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    let _ = reply.send(Err(err.to_string()));
                                }
                            }
                        }
                        DaemonCommand::Reload { reply } => {
                            let res = match load_for_reload(Config::load, &opts.config_path, &config).await {
                                Ok(new_cfg) => {
                                    config = new_cfg.clone();
                                    let new_period = compute_trigger_period_ms(&new_cfg);
                                    let new_sleep_flag = new_cfg.general.poster_on_sleep;
                                    let new_listen_randr = new_cfg.general.listen_randr;
                                    let new_tray = new_cfg.ui.tray;
                                    let new_uid_filter = if new_cfg.triggers.match_current_user_only {
                                        current_effective_uid()
                                    } else {
                                        None
                                    };
                                    let problem = controller.reload_config(new_cfg);
                                    if let Some(problem) = &problem {
                                        warn!(error = %problem, "Config reloaded, but the screens could not follow it");
                                    }
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    scanner.set_uid_filter(new_uid_filter);
                                    if new_period != current_trigger_period_ms {
                                        current_trigger_period_ms = new_period;
                                        trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
                                        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                                    }
                                    let _ = sleep_cfg_tx.send(new_sleep_flag);
                                    randr_events_enabled = controller.backend_mut().set_randr_events_enabled(new_listen_randr);
                                    if new_tray != tray_enabled {
                                        tray.shutdown().await;
                                        tray_enabled = new_tray;
                                        tray = TrayController::start(
                                            tray_enabled,
                                            cmd_tx.clone(),
                                            controller.effective_mode(),
                                            controller.chosen_mode(),
                                        ).await;
                                    } else {
                                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    }
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::config_reloaded(controller.effective_mode(), controller.control_mode()));
                                    Ok(problem)
                                }
                                Err(e) => Err(e),
                            };
                            let _ = reply.send(res);
                        }
                        DaemonCommand::Quit => {
                            info!("Quit komutu alındı; temiz kapanış yapılıyor");
                            break Ok(());
                        }
                    }
                }

                _ = trigger_tick.tick() => {
                    let prev = controller.effective_mode();
                    let res = controller.poll_triggers(&mut scanner, Instant::now());
                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    match res {
                        Ok(changed) => {
                            rate_log.clear("trigger");
                            if changed {
                                if let Some(ref conn) = dbus_conn {
                                    broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                }
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                if controller.effective_mode() != prev {
                                    send_mode_notification(
                                        controller.config().ui.notify,
                                        dbus_conn.as_ref(),
                                        controller.effective_mode(),
                                        controller.control_mode(),
                                    ).await;
                                }
                            }
                        }
                        Err(err) => {
                            rate_log.warn("trigger", &format!("Tetikleyici geçişi uygulanamadı: {err}"));
                        }
                    }
                }

                Some(sleep_ev) = sleep_rx.recv() => {
                    match sleep_ev {
                        SleepEvent::GoingToSleep { ack } => {
                            match controller.on_prepare_for_sleep() {
                                Ok(changed) => {
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    if changed {
                                        if let Some(ref conn) = dbus_conn {
                                            broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                        }
                                        let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                    }
                                }
                                Err(err) => {
                                    warn!(error = %err, "Uyku öncesi poster geçişinde uyarı");
                                }
                            }
                            let _ = ack.send(());
                        }
                        SleepEvent::WokeUp => {
                            controller.on_resumed();
                            let now_t = tokio::time::Instant::now();
                            wake_reconcile_queue.clear();
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(500), true));
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(2000), true));
                            wake_reconcile_queue.push_back((now_t + Duration::from_millis(4500), false));
                        }
                        SleepEvent::ScreenUnlocked => {
                            let now_t = tokio::time::Instant::now();
                            if wake_reconcile_queue.is_empty() {
                                wake_reconcile_queue.push_back((now_t + Duration::from_millis(400), true));
                            }
                        }
                    }
                }

                _ = wake_reconcile_fut => {
                    if let Some((_, force_rearm_jail)) = wake_reconcile_queue.pop_front() {
                        match controller.on_wake_resume(force_rearm_jail) {
                            Ok(changed) => {
                                dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                rate_log.clear("wake");
                                if changed {
                                    if let Some(ref conn) = dbus_conn {
                                        broadcast_state_change(conn, controller.effective_mode(), controller.control_mode()).await;
                                    }
                                    let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                    tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                                }
                            }
                            Err(err) => {
                                rate_log.warn("wake", &format!("Uyanma sonrası poster doğrulama uyarısı: {err}"));
                            }
                        }
                    }
                }

                _ = housekeep_tick.tick() => {
                    #[cfg(feature = "gui")]
                    if updates.poll(controller.can_announce_updates()) {
                        tray.update(controller.effective_mode(), controller.chosen_mode()).await;
                        if let Some(ready) = crate::updates::badge() {
                            crate::notify::announce_update(dbus_conn.as_ref(), ready);
                        }
                    }
                    let now_wall = SystemTime::now();
                    let now_mono = Instant::now();
                    let wall_delta = now_wall.duration_since(last_wall).unwrap_or_default();
                    let mono_delta = now_mono.saturating_duration_since(last_mono);
                    last_wall = now_wall;
                    last_mono = now_mono;
                    if wall_delta > mono_delta + Duration::from_secs(4) {
                        controller.on_resumed();
                        let now_t = tokio::time::Instant::now();
                        wake_reconcile_queue.clear();
                        wake_reconcile_queue.push_back((now_t + Duration::from_millis(400), true));
                        wake_reconcile_queue.push_back((now_t + Duration::from_millis(2200), true));
                    }

                    let state_before = (controller.effective_mode(), controller.control_mode());
                    if let Err(err) = controller.retry_startup_if_needed(&mut scanner, Instant::now()) {
                        rate_log.warn("startup", &format!("Başlangıç düzeni yeniden denemesi: {err}"));
                    } else {
                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                        rate_log.clear("startup");
                    }

                    if let Err(err) = controller.check_artwork_reload(false) {
                        rate_log.warn("artwork", &format!("Poster görseli yenilenemedi: {err}"));
                    } else {
                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                        rate_log.clear("artwork");
                    }

                    if !randr_events_enabled {
                        if let Err(err) = controller.notice_layout_change() {
                            rate_log.warn("poll_randr", &format!("Periyodik topoloji taramasında hata: {err}"));
                        } else {
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            rate_log.clear("poll_randr");
                        }
                    }

                    // A start or a reaction that was repeated can have changed the mode.
                    let state = (controller.effective_mode(), controller.control_mode());
                    if state != state_before {
                        if let Some(ref conn) = dbus_conn {
                            broadcast_state_change(conn, state.0, state.1).await;
                        }
                        let _ = event_tx.send(IpcEvent::mode_changed(state.0, state.1));
                        tray.update(state.0, state.1).await;
                    }
                }

                _ = jail_poll_fut => {
                    controller.backend_mut().poll_pointer_jail();
                }
                _ = controller.next_video_frame() => {}
            }
        };

        ipc_handle.shutdown();
        tray.shutdown().await;
        match exit_result {
            Ok(()) => {
                controller.shutdown();
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// Success only counts for a client that asked for a poster if there is one to show.
    fn mode_reply<B: DisplayBackend>(
        controller: &ModeController<B>,
        requested: RequestedMode,
    ) -> Result<(), String> {
        if requested == RequestedMode::Poster {
            controller.poster_request_result()
        } else {
            Ok(())
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod generic {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result};
    use tokio::sync::{broadcast, mpsc};
    use tokio::time::{self, MissedTickBehavior};
    use tracing::{info, warn};

    use super::{dispatch_artwork_jobs, load_for_reload, queue_reload, warn_about_missing_files};
    use crate::config::Config;
    use crate::core::backend::DisplayBackend;
    use crate::core::types::{ControlMode, EffectiveMode, RequestedMode};
    use crate::daemon::DaemonOptions;
    use crate::ipc::{start_ipc_server, DaemonCommand, IpcEvent};
    use crate::modes::ModeController;
    use crate::platform::{list_running_processes_platform, runtime_capabilities};
    use crate::poster::ComposedPoster;
    use crate::state::{default_lock_path, default_state_path, InstanceLock};
    use crate::triggers::ProcessScanner;
    use perdeon_native::{NativeSessionEvent, NativeTrayAction, NativeTrayState};

    fn build_tray_state<B: DisplayBackend>(ctrl: &ModeController<B>) -> NativeTrayState {
        let turkish = ctrl.config().ui.language.is_turkish();
        let eff = ctrl.effective_mode();
        NativeTrayState {
            is_poster: eff == EffectiveMode::Poster,
            is_mirror: eff == EffectiveMode::Mirror,
            is_auto: ctrl.chosen_mode() == ControlMode::Auto,
            turkish,
            tooltip: crate::notify::tray_title(turkish, eff),
            #[cfg(feature = "gui")]
            update: crate::notify::update_label(turkish).filter(|_| ctrl.can_announce_updates()),
            #[cfg(not(feature = "gui"))]
            update: None,
            announce: false,
        }
    }

    fn sync_native_tray<B>(ctrl: &ModeController<B>)
    where
        B: DisplayBackend + NativeTraySink,
    {
        ctrl.backend().update_native_tray(build_tray_state(ctrl));
    }

    trait NativeTraySink {
        fn update_native_tray(&self, state: NativeTrayState);
        fn drain_native_events(&mut self) -> Vec<NativeSessionEvent>;
    }

    #[cfg(target_os = "windows")]
    impl NativeTraySink for crate::platform::windows_backend::WindowsDisplayBackend {
        fn update_native_tray(&self, state: NativeTrayState) {
            self.update_tray(state);
        }

        fn drain_native_events(&mut self) -> Vec<NativeSessionEvent> {
            self.drain_session_events()
        }
    }

    #[cfg(target_os = "macos")]
    impl NativeTraySink for crate::platform::macos_backend::MacOsDisplayBackend {
        fn update_native_tray(&self, state: NativeTrayState) {
            self.update_menu_bar(state);
        }

        fn drain_native_events(&mut self) -> Vec<NativeSessionEvent> {
            self.drain_session_events()
        }
    }

    fn spawn_settings_gui(config_path: &Path) {
        #[cfg(target_os = "macos")]
        if perdeon_native::macos::activate_open_window() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        // On Windows, prefer sibling `perdeonw.exe` (windowed subsystem) so opening Settings from
        // the taskbar tray never flashes a console window.
        #[cfg(target_os = "windows")]
        let exe = {
            let sibling = exe.with_file_name("perdeonw.exe");
            if sibling.is_file() {
                sibling
            } else {
                exe
            }
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--config").arg(config_path).arg("settings");
        if let Err(err) = cmd.spawn() {
            warn!(error = %err, "Failed to launch Perdeon Settings from system tray/menu bar");
        }
    }

    struct PlatformProcessScanner;

    impl ProcessScanner for PlatformProcessScanner {
        fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
            let running = list_running_processes_platform();
            running
                .into_iter()
                .filter(|p| {
                    watched.iter().any(|w| {
                        p.eq_ignore_ascii_case(w)
                            || p.strip_suffix(".exe")
                                .is_some_and(|s| s.eq_ignore_ascii_case(w))
                    })
                })
                .collect()
        }
    }

    #[cfg(target_os = "macos")]
    pub fn run_macos_main_thread(opts: DaemonOptions) -> Result<()> {
        perdeon_native::macos::run_macos_main_loop(move |host| {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| format!("Failed to initialize Tokio runtime: {e}"))?;
            let result = rt
                .block_on(run_daemon_loop(opts, Some(host)))
                .map_err(|e| format!("{e:#}"));
            // Dropping the runtime would wait for background work without a limit.
            rt.shutdown_timeout(Duration::from_secs(2));
            result
        })
        .map_err(|e| anyhow::anyhow!(e))
    }

    pub async fn run_generic_daemon(opts: DaemonOptions) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            run_daemon_loop(opts, None).await
        }
        #[cfg(not(target_os = "macos"))]
        {
            run_daemon_loop(opts).await
        }
    }

    async fn run_daemon_loop(
        opts: DaemonOptions,
        #[cfg(target_os = "macos")] macos_host: Option<perdeon_native::macos::MacOsHostHandle>,
    ) -> Result<()> {
        let mut config = match Config::load_or_recover_corrupt(&opts.config_path)? {
            Ok(cfg) => cfg,
            Err(report) => {
                warn!(
                    original = %report.original_path.display(),
                    quarantine = %report.backup_path.display(),
                    error = %report.parse_error,
                    "Corrupt config quarantined; starting with recovered config"
                );
                report.recovered_config
            }
        };
        warn_about_missing_files(&config);

        let lock_path = opts.lock_path.unwrap_or_else(default_lock_path);
        let _instance_lock = InstanceLock::acquire(&lock_path)
            .with_context(|| format!("Failed to acquire instance lock: {}", lock_path.display()))?;

        let state_path = opts.state_path.unwrap_or_else(default_state_path);

        #[cfg(target_os = "windows")]
        let backend = crate::platform::windows_backend::WindowsDisplayBackend::connect()?;
        #[cfg(target_os = "macos")]
        let backend =
            crate::platform::macos_backend::MacOsDisplayBackend::connect_with_host(macos_host)?;

        let mut controller = ModeController::new(config.clone(), backend, state_path, opts.no_jail);
        controller.set_nonblocking_artwork(true);
        let mut scanner = PlatformProcessScanner;

        // Everything that can fail or end the daemon is ready before the first layout change, so no
        // early exit leaves the screens in a state nobody restores.
        #[cfg(unix)]
        let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
            .context("Failed to install SIGINT handler")?;
        #[cfg(unix)]
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .context("Failed to install SIGTERM handler")?;
        #[cfg(unix)]
        let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            .context("Failed to install SIGHUP handler")?;

        #[cfg(windows)]
        let mut win_ctrl_c =
            tokio::signal::windows::ctrl_c().context("Failed to install Windows ctrl_c handler")?;
        #[cfg(windows)]
        let mut win_close = tokio::signal::windows::ctrl_close()
            .context("Failed to install Windows ctrl_close handler")?;
        #[cfg(windows)]
        let mut win_logoff = tokio::signal::windows::ctrl_logoff()
            .context("Failed to install Windows ctrl_logoff handler")?;
        #[cfg(windows)]
        let mut win_shutdown = tokio::signal::windows::ctrl_shutdown()
            .context("Failed to install Windows ctrl_shutdown handler")?;

        let (cmd_tx, mut cmd_rx) = mpsc::channel::<DaemonCommand>(64);
        let (event_tx, _) = broadcast::channel::<IpcEvent>(64);
        let ipc_handle =
            start_ipc_server(opts.ipc_endpoint, cmd_tx.clone(), event_tx.clone()).await?;

        let (art_tx, mut art_rx) = mpsc::channel::<Result<ComposedPoster, String>>(16);
        controller.start_watchdog();
        if let Err(err) = controller.startup(&mut scanner, Instant::now()) {
            warn!(error = %err, "Initial display layout setup warning");
        }
        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
        sync_native_tray(&controller);

        let mut current_trigger_period_ms = controller
            .config()
            .triggers
            .poll_ms
            .min(controller.config().general.poll_ms)
            .max(50);
        let mut trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut housekeep_tick = time::interval(Duration::from_secs(2));
        #[cfg(feature = "gui")]
        let mut updates = crate::updates::Monitor::new();
        housekeep_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut native_poll_tick = time::interval(Duration::from_millis(250));
        native_poll_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        info!(
            version = env!("CARGO_PKG_VERSION"),
            ipc = %ipc_handle.endpoint,
            "Perdeon daemon ready"
        );

        let exit_result: Result<()> = loop {
            let platform_term_fut = async {
                #[cfg(unix)]
                {
                    tokio::select! {
                        _ = sigint.recv() => {}
                        _ = sigterm.recv() => {}
                    }
                }
                #[cfg(windows)]
                {
                    tokio::select! {
                        _ = win_ctrl_c.recv() => {}
                        _ = win_close.recv() => {}
                        _ = win_logoff.recv() => {}
                        _ = win_shutdown.recv() => {}
                    }
                }
            };
            let platform_hup_fut = async {
                #[cfg(unix)]
                {
                    let _ = sighup.recv().await;
                }
                #[cfg(not(unix))]
                {
                    std::future::pending::<()>().await;
                }
            };

            tokio::select! {
                _ = platform_term_fut => {
                    info!("Shutdown, logoff or Ctrl+C signal received");
                    break Ok(());
                }
                _ = platform_hup_fut => queue_reload(&cmd_tx),
                Some(art_res) = art_rx.recv() => {
                    match art_res {
                        Ok(composed) => {
                            if let Err(err) = controller.apply_composed_poster(composed) {
                                warn!(error = %err, "Failed to apply background-composed poster");
                            }
                        }
                        Err(err) => {
                            warn!(error = %err, "Background poster composition failed");
                        }
                    }
                }
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        DaemonCommand::SetMode { mode, reply } => {
                            let mut res = controller.set_mode(mode).map(|_| ()).map_err(|e| e.to_string());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if res.is_ok() {
                                sync_native_tray(&controller);
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                if mode == RequestedMode::Poster {
                                    res = controller.poster_request_result();
                                }
                            }
                            let _ = reply.send(res);
                        }
                        DaemonCommand::Toggle { reply } => {
                            let mut res = controller.toggle().map(|_| controller.effective_mode().as_str().to_string()).map_err(|e| e.to_string());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if let Ok(mode) = res {
                                sync_native_tray(&controller);
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                                res = controller.poster_request_result().map(|()| mode);
                            }
                            let _ = reply.send(res);
                        }
                        DaemonCommand::GetStatus { reply } => {
                            let st = controller.status(Instant::now());
                            let _ = reply.send(serde_json::to_string(&st).map_err(|e| e.to_string()));
                        }
                        DaemonCommand::ListDisplays { reply } => {
                            let res = controller
                                .backend_mut()
                                .query_topology()
                                .map_err(|e| e.to_string())
                                .and_then(|t| serde_json::to_value(&t).map_err(|e| e.to_string()));
                            let _ = reply.send(res);
                        }
                        DaemonCommand::GetCapabilities { reply } => {
                            let caps = runtime_capabilities();
                            let _ = reply.send(serde_json::to_value(&caps).map_err(|e| e.to_string()));
                        }
                        DaemonCommand::SessionStarted { reply } => {
                            let res = controller.session_started(Instant::now()).map(|_| ()).map_err(|e| e.to_string());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if res.is_ok() {
                                sync_native_tray(&controller);
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                            }
                            let _ = reply.send(res);
                        }
                        DaemonCommand::SessionEnded { reply } => {
                            let res = controller.session_ended(Instant::now()).map(|_| ()).map_err(|e| e.to_string());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if res.is_ok() {
                                sync_native_tray(&controller);
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                            }
                            let _ = reply.send(res);
                        }
                        DaemonCommand::ConfirmMirror { reply } => {
                            let res = controller.confirm_mirror().map(|_| ()).map_err(|e| e.to_string());
                            dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            if res.is_ok() {
                                sync_native_tray(&controller);
                                let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                            }
                            let _ = reply.send(res);
                        }
                        DaemonCommand::Reload { reply } => {
                            let res = match load_for_reload(Config::load_or_default, &opts.config_path, &config).await {
                                Ok(new_cfg) => {
                                    config = new_cfg.clone();
                                    let new_period = new_cfg.triggers.poll_ms.min(new_cfg.general.poll_ms).max(50);
                                    let problem = controller.reload_config(new_cfg);
                                    if let Some(problem) = &problem {
                                        warn!(error = %problem, "Config reloaded, but the screens could not follow it");
                                    }
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    sync_native_tray(&controller);
                                    if new_period != current_trigger_period_ms {
                                        current_trigger_period_ms = new_period;
                                        trigger_tick = time::interval(Duration::from_millis(current_trigger_period_ms));
                                        trigger_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                                    }
                                    let _ = event_tx.send(IpcEvent::config_reloaded(controller.effective_mode(), controller.control_mode()));
                                    Ok(problem)
                                }
                                Err(e) => Err(e),
                            };
                            let _ = reply.send(res);
                        }
                        DaemonCommand::Quit => break Ok(()),
                    }
                }
                _ = trigger_tick.tick() => {
                    let res = controller.poll_triggers(&mut scanner, Instant::now());
                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    if let Ok(true) = res {
                        sync_native_tray(&controller);
                        let _ = event_tx.send(IpcEvent::mode_changed(controller.effective_mode(), controller.control_mode()));
                    }
                }
                _ = native_poll_tick.tick() => {
                    controller.backend_mut().poll_pointer_jail();
                    let events = controller.backend_mut().drain_native_events();
                    let mut shutdown_requested = false;
                    for ev in events {
                        match ev {
                            NativeSessionEvent::GoingToSleep => {
                                let _ = controller.on_prepare_for_sleep();
                                dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                sync_native_tray(&controller);
                            }
                            NativeSessionEvent::WokeUp | NativeSessionEvent::ScreenUnlocked => {
                                let _ = if ev == NativeSessionEvent::ScreenUnlocked {
                                    controller.on_screen_unlocked()
                                } else {
                                    controller.on_wake_resume(true)
                                };
                                dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                sync_native_tray(&controller);
                            }
                            NativeSessionEvent::ScreenLocked => controller.on_screen_locked(),
                            NativeSessionEvent::DisplayChanged => {
                                if !matches!(controller.notice_layout_change(), Ok(false)) {
                                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                    sync_native_tray(&controller);
                                    let _ = event_tx.send(IpcEvent::display_changed(
                                        controller.effective_mode(),
                                        controller.control_mode(),
                                    ));
                                }
                                // The curtain may have been moved although the layout is the same.
                                let _ = controller.check_artwork_reload(false);
                                dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                            }
                            NativeSessionEvent::ShutdownRequested => {
                                shutdown_requested = true;
                            }
                            NativeSessionEvent::TrayAction(action) => match action {
                                NativeTrayAction::SetPoster => {
                                    if controller.set_mode(RequestedMode::Poster).is_ok() {
                                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                        sync_native_tray(&controller);
                                        let _ = event_tx.send(IpcEvent::mode_changed(
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ));
                                    }
                                }
                                NativeTrayAction::SetMirror => {
                                    if controller.set_mode(RequestedMode::Mirror).is_ok() {
                                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                        sync_native_tray(&controller);
                                        let _ = event_tx.send(IpcEvent::mode_changed(
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ));
                                    }
                                }
                                NativeTrayAction::SetAuto => {
                                    if controller.set_mode(RequestedMode::Auto).is_ok() {
                                        dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                                        sync_native_tray(&controller);
                                        let _ = event_tx.send(IpcEvent::mode_changed(
                                            controller.effective_mode(),
                                            controller.control_mode(),
                                        ));
                                    }
                                }
                                NativeTrayAction::OpenSettings => {
                                    spawn_settings_gui(&opts.config_path);
                                }
                                NativeTrayAction::Quit => {
                                    shutdown_requested = true;
                                }
                            },
                        }
                    }
                    if shutdown_requested {
                        info!("Native session/tray shutdown requested; restoring display layout");
                        break Ok(());
                    }
                }
                _ = housekeep_tick.tick() => {
                    #[cfg(feature = "gui")]
                    if updates.poll(controller.can_announce_updates()) {
                        let mut state = build_tray_state(&controller);
                        state.announce = state.update.is_some();
                        controller.backend().update_native_tray(state);
                    }
                    if let Some(reason) = controller.backend().connection_lost() {
                        break Err(anyhow::anyhow!("Display server connection lost: {reason}"));
                    }
                    if let Err(err) = controller.retry_startup_if_needed(&mut scanner, Instant::now()) {
                        warn!(error = %err, "The display layout could not be brought in order; retrying later");
                    }
                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    if let Ok(true) = controller.notice_layout_change() {
                        let _ = event_tx.send(IpcEvent::display_changed(
                            controller.effective_mode(),
                            controller.control_mode(),
                        ));
                    }
                    let _ = controller.check_artwork_reload(false);
                    dispatch_artwork_jobs(controller.take_pending_artwork_jobs(), &art_tx);
                    sync_native_tray(&controller);
                }
                _ = controller.next_video_frame() => {}
            }
        };

        ipc_handle.shutdown();
        if exit_result.is_ok() {
            controller.shutdown();
        }
        exit_result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PosterConfig;

    #[test]
    fn a_picture_is_drawn_by_one_job_at_a_time() {
        let key = |width| {
            (
                width,
                1080,
                ArtworkSignature::capture(&PosterConfig::default()),
            )
        };
        let drawing = ArtworkInProgress::begin(key(1920)).unwrap();
        assert!(ArtworkInProgress::begin(key(1920)).is_none());
        assert!(ArtworkInProgress::begin(key(1280)).is_some());

        // Also a job that panics clears the way for the next one.
        let job = std::thread::spawn(move || {
            let _drawing = drawing;
            std::panic::resume_unwind(Box::new("the decoder gave up"));
        });
        assert!(job.join().is_err());
        assert!(ArtworkInProgress::begin(key(1920)).is_some());
    }
}
