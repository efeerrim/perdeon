use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, FontId, Frame, Layout, Margin, RichText, Rounding,
    Stroke, TextureHandle, TextureOptions, Vec2,
};

use crate::config::{
    config_backup_path, Config, LogoWidth, PointerPolicy, ProtectionMode, RestoreMode, Rollback,
};
use crate::core::capabilities::PlatformCapabilities;
use crate::core::control::DiagnosticsReport;
use crate::core::layout::resolve_roles;
use crate::core::types::{EffectiveMode, JailBackendKind, Rect, RequestedMode, ScreenTopology};
use crate::gui::apps::Catalog;
use crate::gui::capabilities_tab::render_capabilities_tab;
use crate::gui::i18n::Lang;
use crate::gui::ipc_bridge;
use crate::gui::only_window::{on_wayland, OnlyWindow};
use crate::gui::permissions::{GnomeExtension, Permissions};
use crate::gui::profiles_tab::{render_profiles_and_diff_tab, ProfileTabAction};
use crate::gui::screens::{model_names, screens, Screen};
use crate::gui::service_tab::{render_service_tab, ServiceTabAction};
use crate::gui::setup::Setup;
use crate::gui::theme::{apply_theme, resolve_dark_mode, Palette};
use crate::gui::widgets::{
    collapse_home, focus_ring, follow_focus, heading, heading_font, plain_button, scroll_page,
};
use crate::modes::StatusReport;
use crate::platform::query_monitors_platform;
use crate::poster::{compose_poster, render_preview_to_file, ArtworkSignature, Logo};

/// Below this window width the navigation moves from the left edge to the top.
const NARROW: f32 = 720.0;
const PREVIEW_WIDTH: u32 = 960;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Home,
    Poster,
    Automatic,
    Settings,
    // Advanced settings
    Displays,
    Triggers,
    Profiles,
    Capabilities,
    Service,
}

impl Page {
    fn is_advanced(self) -> bool {
        !matches!(
            self,
            Self::Home | Self::Poster | Self::Automatic | Self::Settings
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoticeKind {
    Info,
    Success,
    Error,
}

struct Notice {
    kind: NoticeKind,
    text: String,
    /// The technical reason, shown on request.
    detail: Option<String>,
    show_detail: bool,
    since: Instant,
}

pub(super) enum BgEvent {
    ReleaseCheck(Box<Result<crate::updates::Status, crate::updates::Failure>>),
    VerifiedFolder(Result<PathBuf, crate::updates::Failure>),
    PreviewReady {
        gen: u64,
        image: Result<(ColorImage, Option<crate::video::Source>), String>,
    },
    DaemonStatus(Box<Result<StatusReport, String>>),
    CapabilitiesLoaded(Box<PlatformCapabilities>),
    DiagnosticsLoaded(Box<DiagnosticsReport>),
    Screens(Box<Result<ScreenTopology, String>>),
    Apps(Box<Catalog>),
    StartsAtLogin(bool),
    /// Perdeon was asked to run in the background, and perhaps to change the mode.
    ServiceStarted(Result<(), String>),
    SetupFinished(Result<(), String>),
    GnomeExtensionInstalled(Result<Box<PlatformCapabilities>, String>),
    ActionResult {
        ok: bool,
        message: String,
        detail: Option<String>,
    },
    RollbackDone(Box<Result<(Rollback, ipc_bridge::ReloadOutcome), String>>),
    PickedFile {
        target: FilePickTarget,
        path: Option<PathBuf>,
    },
    #[cfg_attr(target_os = "macos", allow(dead_code))] // The system dialog is always there.
    NoFilePicker(FilePickTarget),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilePickTarget {
    Background,
    Logo,
    ExportPreview,
    ExportConfig,
    ImportConfig,
}

pub struct SettingsApp {
    pub(super) config_path: PathBuf,
    pub(super) saved_config: Config,
    pub(super) config: Config,

    pub(super) page: Page,
    pub(super) updates: super::updates::Updates,
    /// The first steps, instead of the pages.
    pub(super) setup: Option<Setup>,
    pub(super) lang: Lang,
    pub(super) dark_mode: bool,
    pub(super) palette: Palette,

    pub(super) hex_input: String,
    pub(super) logo_width_is_px: bool,
    pub(super) logo_width_val: f32,
    /// The picture to come back to after trying a plain color.
    pub(super) last_background: String,
    pub(super) restore_custom_input: String,
    pub(super) new_process_input: String,
    pub(super) running_procs_filter: String,
    pub(super) running_procs: Vec<String>,
    pub(super) show_running_picker: bool,
    pub(super) custom_poster_output: String,
    new_profile_name: String,

    pub(super) topology: Option<ScreenTopology>,
    pub(super) topology_error: Option<String>,
    screen_labels: BTreeMap<String, String>,
    last_screen_poll: Instant,
    pub(super) daemon_status: Option<StatusReport>,
    pub(super) daemon_error: Option<String>,
    last_daemon_poll: Instant,
    /// Since when Perdeon is being started.
    pub(super) starting: Option<Instant>,
    /// The mode the user has just chosen, until the background program reports it.
    pub(super) wanted_mode: Option<(RequestedMode, Instant)>,
    pub(super) capabilities: PlatformCapabilities,
    pub(super) permissions: Permissions,
    last_permission_check: Instant,
    /// When the pointer permission came, until the running Perdeon has shown that it can use it.
    permission_came: Option<Instant>,
    diagnostics: Option<DiagnosticsReport>,
    pub(super) starts_at_login: Option<bool>,

    pub(super) apps: Option<Catalog>,
    apps_loading: bool,
    pub(super) show_app_picker: bool,

    pub(super) preview_texture: Option<TextureHandle>,
    pub(super) poster_thumbnails: Vec<(crate::presets::Preset, TextureHandle)>,
    pub(super) video_source: Option<crate::video::Source>,
    pub(super) preview_error: Option<String>,
    pub(super) preview_loading: bool,
    preview_gen: u64,
    preview_dirty: bool,
    fitted_to_screen: bool,
    only_window: OnlyWindow,
    preview_debounce_at: Option<Instant>,

    /// Changes on the technical pages wait for a click on Save.
    manual_draft: bool,
    /// Changes on the simple pages are saved shortly after the last one.
    autosave: Option<(Config, Instant)>,
    autosave_failed: Option<Config>,

    pub(super) bg_tx: mpsc::Sender<BgEvent>,
    bg_rx: mpsc::Receiver<BgEvent>,
    notice: Option<Notice>,
}

impl SettingsApp {
    /// `start_service` starts Perdeon in the background as well, for a click on the app icon.
    pub(super) fn new(
        cc: &eframe::CreationContext<'_>,
        config_path: PathBuf,
        start_service: bool,
        only_window: OnlyWindow,
    ) -> Self {
        let first_start = is_first_start(&config_path);
        let (config, problem) = match Config::load_or_default(&config_path) {
            Ok(cfg) => (cfg, None),
            Err(err) => (Config::default(), Some(err.to_string())),
        };
        let lang = Lang::resolve(config.ui.language);
        let dark_mode = resolve_dark_mode(config.ui.theme);
        let palette = apply_theme(&cc.egui_ctx, dark_mode);
        let capabilities = crate::platform::runtime_capabilities();
        let permissions = Permissions::read(&capabilities);
        let (bg_tx, bg_rx) = mpsc::channel();
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .unwrap_or_else(Instant::now);

        let mut app = Self {
            config_path,
            saved_config: config.clone(),
            last_background: config.poster.background.clone(),
            config,
            page: Page::Home,
            updates: super::updates::Updates::new(),
            setup: None,
            lang,
            dark_mode,
            palette,
            hex_input: String::new(),
            logo_width_is_px: false,
            logo_width_val: 0.0,
            restore_custom_input: String::new(),
            new_process_input: String::new(),
            running_procs_filter: String::new(),
            running_procs: Vec::new(),
            show_running_picker: false,
            custom_poster_output: String::new(),
            new_profile_name: String::new(),
            topology: None,
            topology_error: None,
            screen_labels: BTreeMap::new(),
            last_screen_poll: Instant::now(),
            daemon_status: None,
            daemon_error: None,
            last_daemon_poll: long_ago,
            starting: None,
            wanted_mode: None,
            capabilities,
            permissions,
            last_permission_check: Instant::now(),
            permission_came: None,
            diagnostics: None,
            starts_at_login: None,
            apps: None,
            apps_loading: false,
            show_app_picker: false,
            preview_texture: None,
            poster_thumbnails: Vec::new(),
            video_source: None,
            preview_error: None,
            preview_loading: false,
            preview_gen: 0,
            preview_dirty: true,
            fitted_to_screen: false,
            only_window,
            preview_debounce_at: Some(Instant::now()),
            manual_draft: false,
            autosave: None,
            autosave_failed: None,
            bg_tx,
            bg_rx,
            notice: None,
        };
        app.sync_inputs_from_config();
        app.refresh_monitors();
        app.load_apps(&cc.egui_ctx);
        app.read_starts_at_login(&cc.egui_ctx);
        if let Some(problem) = problem {
            app.tell_error(
                app.lang.t(
                    "Ayarlarınız okunamadı. Şimdilik varsayılan ayarlar gösteriliyor.",
                    "Your settings could not be read. Default settings are shown for now.",
                ),
                Some(problem),
            );
        }
        if first_start {
            app.setup = Some(Setup::new(&app.capabilities));
            app.poll_daemon_async(cc.egui_ctx.clone());
        } else if start_service {
            app.run_service(&cc.egui_ctx, None);
        } else {
            app.poll_daemon_async(cc.egui_ctx.clone());
        }
        app
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.config != self.saved_config
    }

    fn sync_inputs_from_config(&mut self) {
        self.hex_input = self.config.poster.background_color.to_string();
        (self.logo_width_is_px, self.logo_width_val) = match self.config.poster.logo_width {
            LogoWidth::Percent(p) => (false, p as f32),
            LogoWidth::Pixels(px) => (true, px as f32),
        };
        self.restore_custom_input = match &self.config.mirror.restore_mode {
            RestoreMode::Explicit { .. } => self.config.mirror.restore_mode.to_string(),
            _ => "3840x2160@30".to_string(),
        };
        if !self.config.poster.background.is_empty() {
            self.last_background = self.config.poster.background.clone();
        }
    }

    fn sync_ui_fields_from_config(&mut self, ctx: &egui::Context) {
        self.sync_inputs_from_config();
        self.apply_look(ctx);
        self.mark_preview_dirty();
    }

    /// Takes over the language and the theme of the configuration.
    pub(super) fn apply_look(&mut self, ctx: &egui::Context) {
        let lang = Lang::resolve(self.config.ui.language);
        if lang != self.lang {
            self.lang = lang;
            self.load_apps(ctx);
        }
        self.dark_mode = resolve_dark_mode(self.config.ui.theme);
        self.palette = apply_theme(ctx, self.dark_mode);
    }

    pub(super) fn tell(&mut self, kind: NoticeKind, text: impl Into<String>) {
        self.notice = Some(Notice {
            kind,
            text: text.into(),
            detail: None,
            show_detail: false,
            since: Instant::now(),
        });
    }

    pub(super) fn tell_error(&mut self, text: &str, detail: Option<String>) {
        self.tell(NoticeKind::Error, text);
        if let Some(notice) = &mut self.notice {
            notice.detail = detail.filter(|d| !d.is_empty());
        }
    }

    /// Runs `work` on its own thread and sends what it returns.
    pub(super) fn in_background(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce() -> BgEvent + Send + 'static,
    ) {
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    /// Like [`Self::in_background`], and asks for the status afterwards.
    fn change_in_background(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce() -> BgEvent + Send + 'static,
    ) {
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            let _ = tx.send(BgEvent::DaemonStatus(Box::new(ipc_bridge::fetch_status())));
            ctx.request_repaint();
        });
    }

    pub(super) fn mark_preview_dirty(&mut self) {
        self.video_source = None;
        self.preview_error = None;
        self.preview_dirty = true;
        self.preview_debounce_at = Some(Instant::now() + Duration::from_millis(120));
    }

    fn trigger_preview_render(&mut self, ctx: &egui::Context) {
        self.preview_dirty = false;
        self.preview_debounce_at = None;
        self.preview_gen = self.preview_gen.wrapping_add(1);
        let gen = self.preview_gen;
        self.preview_loading = true;

        let (screen_width, screen_height) = self.target_preview_dims();
        let scale = f64::from(PREVIEW_WIDTH) / f64::from(screen_width.max(1));
        let height = (f64::from(screen_height) * scale)
            .round()
            .clamp(1.0, 4096.0) as u32;
        let mut poster_cfg = self.config.poster.clone();
        if let LogoWidth::Pixels(px) = poster_cfg.logo_width {
            poster_cfg.logo_width =
                LogoWidth::Pixels((f64::from(px) * scale).round().max(1.0) as u32);
        }
        self.in_background(ctx, move || {
            let size = [PREVIEW_WIDTH as usize, height as usize];
            let image = if poster_cfg.is_video() && poster_cfg.preset().is_none() {
                crate::video::preview(&poster_cfg, PREVIEW_WIDTH, height).and_then(
                    |(mut frame, source)| {
                        if let Some(logo) = Logo::load(&poster_cfg, PREVIEW_WIDTH, height)
                            .map_err(|e| e.to_string())?
                        {
                            logo.paint(&mut frame);
                        }
                        Ok((
                            ColorImage::from_rgba_unmultiplied(size, &frame),
                            Some(source),
                        ))
                    },
                )
            } else {
                let signature = ArtworkSignature::capture(&poster_cfg);
                compose_poster(PREVIEW_WIDTH, height, &poster_cfg, signature)
                    .map(|poster| {
                        (
                            ColorImage::from_rgba_unmultiplied(size, poster.rgba()),
                            None,
                        )
                    })
                    .map_err(|e| e.to_string())
            };
            BgEvent::PreviewReady { gen, image }
        });
    }

    fn poll_daemon_async(&mut self, ctx: egui::Context) {
        self.last_daemon_poll = Instant::now();
        self.in_background(&ctx, || {
            BgEvent::DaemonStatus(Box::new(ipc_bridge::fetch_status()))
        });
    }

    fn refresh_capabilities_async(&self, ctx: &egui::Context) {
        self.in_background(ctx, || {
            BgEvent::CapabilitiesLoaded(Box::new(ipc_bridge::fetch_capabilities()))
        });
    }

    fn refresh_diagnostics_async(&self, ctx: &egui::Context) {
        let path = self.config_path.clone();
        self.in_background(ctx, move || {
            BgEvent::DiagnosticsLoaded(Box::new(ipc_bridge::fetch_diagnostics(&path)))
        });
    }

    pub(super) fn load_apps(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        // AppKit answers only on the main thread, and at once.
        if cfg!(target_os = "macos") {
            self.apps = Some(Catalog::load(lang));
        } else if !self.apps_loading {
            self.apps_loading = true;
            self.in_background(ctx, move || BgEvent::Apps(Box::new(Catalog::load(lang))));
        }
    }

    fn read_starts_at_login(&self, ctx: &egui::Context) {
        self.in_background(ctx, || {
            BgEvent::StartsAtLogin(crate::service::starts_at_login())
        });
    }

    pub(super) fn set_starts_at_login(&mut self, on: bool, ctx: &egui::Context) {
        self.starts_at_login = Some(on);
        let path = self.config_path.clone();
        let tx = self.bg_tx.clone();
        let lang = self.lang;
        self.in_background(ctx, move || {
            if let Err(err) = crate::service::set_starts_at_login(on, &path) {
                let _ = tx.send(BgEvent::ActionResult {
                    ok: false,
                    message: lang
                        .t(
                            "Otomatik başlatma ayarı değiştirilemedi.",
                            "The start with the computer could not be changed.",
                        )
                        .to_owned(),
                    detail: Some(format!("{err:#}")),
                });
            }
            BgEvent::StartsAtLogin(crate::service::starts_at_login())
        });
    }

    /// Makes sure that Perdeon runs in the background, then switches to `mode`.
    pub(super) fn run_service(&mut self, ctx: &egui::Context, mode: Option<RequestedMode>) {
        self.starting = Some(Instant::now());
        self.last_daemon_poll = Instant::now();
        let path = self.config_path.clone();
        self.change_in_background(ctx, move || {
            BgEvent::ServiceStarted(
                bring_up(&path).and_then(|()| mode.map_or(Ok(()), ipc_bridge::send_mode)),
            )
        });
    }

    /// The three modes of the main page.
    pub(super) fn choose_mode(&mut self, mode: RequestedMode, ctx: &egui::Context) {
        self.wanted_mode = Some((mode, Instant::now()));
        if self.daemon_status.is_none() {
            self.run_service(ctx, Some(mode));
            return;
        }
        let lang = self.lang;
        self.change_in_background(ctx, move || {
            let result = ipc_bridge::send_mode(mode);
            BgEvent::ActionResult {
                ok: result.is_ok(),
                message: match (&result, mode) {
                    (Ok(()), RequestedMode::Poster) => {
                        lang.t("Poster gösteriliyor.", "The poster is showing.")
                    }
                    (Ok(()), RequestedMode::Mirror) => {
                        lang.t("Ekranınız paylaşılıyor.", "Your screen is shared.")
                    }
                    (Ok(()), RequestedMode::Auto) => {
                        lang.t("Otomatik geçiş açıldı.", "Automatic switching is on.")
                    }
                    (Err(_), _) => lang.t(
                        "Ekran değiştirilemedi. Lütfen yeniden deneyin.",
                        "The screen could not be changed. Please try again.",
                    ),
                }
                .to_owned(),
                detail: result.err(),
            }
        });
    }

    pub(super) fn confirm_sharing(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        self.change_in_background(ctx, move || {
            let result = ipc_bridge::send_confirm_mirror();
            BgEvent::ActionResult {
                ok: result.is_ok(),
                message: match result {
                    Ok(()) => lang.t("Ekranınız paylaşılıyor.", "Your screen is shared."),
                    Err(_) => lang.t(
                        "Ekranınız paylaşılamadı. Lütfen yeniden deneyin.",
                        "Your screen could not be shared. Please try again.",
                    ),
                }
                .to_owned(),
                detail: result.err(),
            }
        });
    }

    /// Asks the background program to read the settings again and to set up the screens anew.
    pub(super) fn reload_service(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        self.change_in_background(ctx, move || {
            reload_result(
                ipc_bridge::send_reload_detailed(),
                lang.t(
                    "Ekranlar yeniden ayarlandı.",
                    "The screens were set up again.",
                )
                .to_owned(),
                lang,
            )
        });
    }

    /// Perdeon switches a connected screen on when it starts, and only then.
    pub(super) fn restart_service(&mut self, ctx: &egui::Context) {
        self.starting = Some(Instant::now());
        self.last_daemon_poll = Instant::now();
        let path = self.config_path.clone();
        self.change_in_background(ctx, move || {
            let stopped = ipc_bridge::send_quit().and_then(|()| {
                let gone = (0..40).any(|_| {
                    std::thread::sleep(Duration::from_millis(250));
                    ipc_bridge::fetch_status().is_err()
                });
                gone.then_some(())
                    .ok_or_else(|| "Perdeon did not stop in time".to_owned())
            });
            BgEvent::ServiceStarted(stopped.and_then(|()| bring_up(&path)))
        });
    }

    pub(super) fn quit_service(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        self.change_in_background(ctx, move || {
            let result = ipc_bridge::send_quit();
            BgEvent::ActionResult {
                ok: result.is_ok(),
                message: match result {
                    Ok(()) => lang.t(
                        "Perdeon kapatıldı. Ekranlarınız eski haline döndü.",
                        "Perdeon is off. Your screens are back to normal.",
                    ),
                    Err(_) => lang.t("Perdeon kapatılamadı.", "Perdeon could not be turned off."),
                }
                .to_owned(),
                detail: result.err(),
            }
        });
    }

    fn run_rollback_async(&mut self, ctx: &egui::Context) {
        let path = self.config_path.clone();
        self.change_in_background(ctx, move || {
            BgEvent::RollbackDone(Box::new(ipc_bridge::rollback_saved_config(&path)))
        });
    }

    #[cfg(target_os = "linux")]
    fn run_systemd_action(&mut self, verb: &'static str, ctx: &egui::Context) {
        let lang = self.lang;
        // The unit is the installed daemon; a window opened for another instance must not control it.
        if crate::ipc::is_isolated_instance() {
            self.tell_error(
                lang.t(
                    "Bu pencere ayrı bir Perdeon örneğine bağlı; kurulu servisi yönetemez.",
                    "This window belongs to a separate Perdeon instance and cannot control the installed service.",
                ),
                None,
            );
            return;
        }
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let out = crate::service::quiet_command("systemctl")
                .args(["--user", verb, "perdeon.service"])
                .output();
            let (ok, detail) = match out {
                Ok(o) if o.status.success() => (true, None),
                Ok(o) => (
                    false,
                    Some(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                ),
                Err(e) => (false, Some(format!("systemctl: {e}"))),
            };
            let message = match (ok, verb) {
                (true, "start") => {
                    lang.t("Perdeon servisi başlatıldı.", "Perdeon service started.")
                }
                (true, "restart") => lang.t(
                    "Perdeon servisi yeniden başlatıldı.",
                    "Perdeon service restarted.",
                ),
                (true, _) => lang.t("Perdeon servisi durduruldu.", "Perdeon service stopped."),
                (false, _) => lang.t(
                    "Servis komutu başarısız oldu.",
                    "The service command failed.",
                ),
            };
            let _ = tx.send(BgEvent::ActionResult {
                ok,
                message: message.to_owned(),
                detail,
            });
            std::thread::sleep(Duration::from_millis(600));
            let _ = tx.send(BgEvent::DaemonStatus(Box::new(ipc_bridge::fetch_status())));
            ctx.request_repaint();
        });
    }

    /// Keeps the buttons at the lower edge out from under a taskbar on low screens. The size of
    /// the screen is only known once the window is on it, on Wayland a few frames later.
    fn fit_to_screen(&mut self, ctx: &egui::Context) {
        if self.fitted_to_screen {
            return;
        }
        let (screen, window) = ctx.input(|i| (i.viewport().monitor_size, i.screen_rect().size()));
        let Some(screen) = screen.filter(|s| s.x > 1.0 && s.y > 1.0) else {
            return;
        };
        self.fitted_to_screen = true;
        // Title bar, taskbar or menu bar and Dock together.
        let room = egui::vec2(screen.x - 40.0, screen.y - 130.0);
        let size = window.min(room).max(egui::vec2(480.0, 480.0));
        if size != window {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
    }

    pub(super) fn install_gnome_extension(&mut self, ctx: &egui::Context) {
        self.in_background(ctx, || {
            BgEvent::GnomeExtensionInstalled(
                crate::service::install_gnome_extension()
                    .map(|()| {
                        // A shell that knows the extension from before starts it at once.
                        std::thread::sleep(Duration::from_millis(700));
                        Box::new(crate::platform::runtime_capabilities())
                    })
                    .map_err(|e| format!("{e:#}")),
            )
        });
    }

    pub(super) fn open_file_picker(&mut self, target: FilePickTarget, ctx: &egui::Context) {
        let lang = self.lang;
        // A message about an earlier attempt would sit next to the open dialog.
        self.notice = None;
        let run_dialog = move || {
            // The portal client spawns its D-Bus tasks on the runtime it finds here and panics
            // without one.
            #[cfg(target_os = "linux")]
            let runtime = super::ipc_bridge::shared_runtime();
            #[cfg(target_os = "linux")]
            let _entered = runtime.as_ref().ok().map(|rt| rt.enter());

            let dialog = rfd::FileDialog::new();
            let home = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from);
            // Turkish Linux desktops translate the folder on the disk, the other systems do not.
            let pictures = home.as_ref().and_then(|home| {
                ["Pictures", "Resimler"]
                    .map(|name| home.join(name))
                    .into_iter()
                    .find(|folder| folder.is_dir())
            });
            let start_in = |dialog: rfd::FileDialog, folder: Option<PathBuf>| match folder {
                Some(folder) => dialog.set_directory(folder),
                None => dialog,
            };
            let from_home = |dialog| start_in(dialog, home.clone());
            let from_pictures = |dialog| start_in(dialog, pictures.or_else(|| home.clone()));
            match target {
                FilePickTarget::Background => from_pictures(dialog)
                    .set_title(lang.t("Resim veya video seçin", "Choose a picture or video"))
                    .add_filter(
                        lang.t("Resimler ve videolar", "Pictures and videos"),
                        &[
                            "png", "jpg", "jpeg", "mp4", "m4v", "mov", "mkv", "webm", "PNG", "JPG",
                            "JPEG", "MP4", "M4V", "MOV", "MKV", "WEBM",
                        ],
                    )
                    .pick_file(),
                FilePickTarget::Logo => from_pictures(dialog)
                    .set_title(lang.t("Logonuzu seçin", "Choose your logo"))
                    .add_filter("PNG", &["png", "PNG"])
                    .pick_file(),
                FilePickTarget::ExportPreview => dialog
                    .set_title(lang.t(
                        "Posteri resim olarak kaydet",
                        "Save the poster as a picture",
                    ))
                    .set_file_name("perdeon-preview.png")
                    .add_filter("PNG", &["png"])
                    .save_file(),
                FilePickTarget::ExportConfig => dialog
                    .set_title(lang.t("Ayarları dosyaya kaydet", "Save the settings to a file"))
                    .set_file_name("perdeon-config.toml")
                    .add_filter("TOML", &["toml"])
                    .save_file(),
                FilePickTarget::ImportConfig => from_home(dialog)
                    .set_title(lang.t("Ayar dosyasını seçin", "Choose a settings file"))
                    .add_filter("TOML", &["toml"])
                    .pick_file(),
            }
        };

        // AppKit NSOpenPanel/NSSavePanel MUST run on the main thread on macOS; Linux/Windows
        // keep the dialog off the UI thread so egui stays responsive.
        #[cfg(target_os = "macos")]
        {
            let path = run_dialog();
            let _ = self.bg_tx.send(BgEvent::PickedFile { target, path });
            ctx.request_repaint();
        }
        #[cfg(not(target_os = "macos"))]
        self.in_background(ctx, move || {
            let opened = Instant::now();
            let path = run_dialog();
            // Nobody closes a dialog this fast: the desktop has none to show.
            if cfg!(target_os = "linux")
                && path.is_none()
                && opened.elapsed() < Duration::from_millis(250)
            {
                return BgEvent::NoFilePicker(target);
            }
            BgEvent::PickedFile { target, path }
        });
    }

    fn picked_file(&mut self, target: FilePickTarget, path: PathBuf, ctx: &egui::Context) {
        let lang = self.lang;
        match target {
            FilePickTarget::Background => self.use_background(&path),
            FilePickTarget::Logo => {
                self.config.poster.logo = Some(collapse_home(&path));
                self.mark_preview_dirty();
            }
            FilePickTarget::ExportPreview => {
                // Off the UI thread: a 4K picture takes a moment.
                let (w, h) = self.target_preview_dims();
                let poster_cfg = self.config.poster.clone();
                self.in_background(ctx, move || {
                    let result = render_preview_to_file(&poster_cfg, w, h, &path);
                    BgEvent::ActionResult {
                        ok: result.is_ok(),
                        message: match result {
                            Ok(()) => lang.t("Poster kaydedildi.", "The poster was saved."),
                            Err(_) => {
                                lang.t("Poster kaydedilemedi.", "The poster could not be saved.")
                            }
                        }
                        .to_owned(),
                        detail: result.err().map(|e| e.to_string()),
                    }
                });
            }
            FilePickTarget::ExportConfig => match self.config.save(&path) {
                Ok(()) => self.tell(
                    NoticeKind::Success,
                    lang.t(
                        "Ayarlar dosyaya kaydedildi.",
                        "The settings were saved to the file.",
                    ),
                ),
                Err(err) => self.tell_error(
                    lang.t(
                        "Ayarlar dosyaya kaydedilemedi.",
                        "The settings could not be saved to the file.",
                    ),
                    Some(err.to_string()),
                ),
            },
            FilePickTarget::ImportConfig => match Config::load(&path) {
                Ok(config) => {
                    self.config = config;
                    self.manual_draft = true;
                    self.sync_ui_fields_from_config(ctx);
                    self.tell(
                        NoticeKind::Info,
                        lang.t(
                            "Ayarlar dosyadan yüklendi. Kullanmak için kaydedin.",
                            "The settings were loaded from the file. Save them to use them.",
                        ),
                    );
                }
                Err(err) => self.tell_error(
                    lang.t(
                        "Bu dosya bir Perdeon ayar dosyası değil.",
                        "This file is not a Perdeon settings file.",
                    ),
                    Some(err.to_string()),
                ),
            },
        }
    }

    pub(super) fn use_background(&mut self, path: &Path) {
        self.config.poster.select_background(collapse_home(path));
        self.last_background = self.config.poster.background.clone();
        self.mark_preview_dirty();
    }

    /// Writes the changes and hands them to the running Perdeon. `quiet` tells only about problems.
    fn save_and_apply(&mut self, ctx: &egui::Context, quiet: bool) -> bool {
        self.autosave = None;
        let lang = self.lang;
        // Only what was edited here: the CLI or an MCP client may have changed the rest meanwhile.
        let saved = self
            .config
            .validate_new_files(&self.saved_config)
            .and_then(|()| {
                self.config
                    .save_changes_since(&self.saved_config, &self.config_path)
            });
        let merged = match saved {
            Ok(merged) => merged,
            Err(err) => {
                self.autosave_failed = Some(self.config.clone());
                self.tell_error(
                    lang.t(
                        "Değişiklik kaydedilemedi.",
                        "The change could not be saved.",
                    ),
                    Some(err.to_string()),
                );
                return false;
            }
        };
        self.manual_draft = false;
        self.saved_config = merged.clone();
        if merged != self.config {
            self.config = merged;
            self.sync_ui_fields_from_config(ctx);
        }
        self.change_in_background(ctx, move || {
            let message = if quiet {
                String::new()
            } else {
                lang.t("Ayarlar kaydedildi.", "The settings were saved.")
                    .to_owned()
            };
            reload_result(ipc_bridge::send_reload_detailed(), message, lang)
        });
        true
    }

    fn revert_changes(&mut self, ctx: &egui::Context) {
        self.config = self.saved_config.clone();
        self.manual_draft = false;
        self.sync_ui_fields_from_config(ctx);
    }

    /// Saves changes of the simple pages once the user has stopped changing things.
    fn autosave(&mut self, ctx: &egui::Context) {
        if !self.is_dirty() {
            self.manual_draft = false;
            self.autosave = None;
            return;
        }
        if self.page.is_advanced() {
            self.manual_draft = true;
        }
        if self.manual_draft
            || self.setup.is_some()
            || self.autosave_failed.as_ref() == Some(&self.config)
        {
            return;
        }
        const PAUSE: Duration = Duration::from_millis(400);
        match &self.autosave {
            Some((config, at)) if *config == self.config => {
                if Instant::now() >= *at && !ctx.input(|i| i.pointer.any_down()) {
                    self.save_and_apply(ctx, true);
                    return;
                }
            }
            _ => self.autosave = Some((self.config.clone(), Instant::now() + PAUSE)),
        }
        ctx.request_repaint_after(PAUSE);
    }

    /// Saves the choices of the setup and brings Perdeon into the chosen state.
    pub(super) fn finish_setup(&mut self, setup: &Setup, ctx: &egui::Context) -> bool {
        let lang = self.lang;
        self.settle_setup();
        if let Err(err) = self
            .config
            .validate_new_files(&self.saved_config)
            .and_then(|()| self.config.save(&self.config_path))
        {
            self.tell_error(
                lang.t("Kurulum kaydedilemedi.", "The setup could not be saved."),
                Some(err.to_string()),
            );
            return false;
        }
        self.saved_config = self.config.clone();
        self.starting = Some(Instant::now());
        let path = self.config_path.clone();
        let login = setup
            .start_at_login
            .filter(|on| Some(*on) != self.starts_at_login);
        self.starts_at_login = setup.start_at_login.or(self.starts_at_login);
        self.change_in_background(ctx, move || {
            let result = login
                .map_or(Ok(()), |on| {
                    crate::service::set_starts_at_login(on, &path).map_err(|e| format!("{e:#}"))
                })
                // Perdeon should run even if it cannot start by itself next time.
                .and(bring_up(&path))
                .and_then(|()| match ipc_bridge::send_reload_detailed() {
                    ipc_bridge::ReloadOutcome::Failed(err) => Err(err),
                    _ => ipc_bridge::send_mode(RequestedMode::Auto),
                });
            BgEvent::SetupFinished(result)
        });
        true
    }

    fn drain_bg_events(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::ReleaseCheck(result) => self.update_finished(*result),
                BgEvent::VerifiedFolder(result) => self.reveal_update(result),
                BgEvent::PreviewReady { gen, image } => {
                    if gen != self.preview_gen || self.preview_dirty {
                        continue;
                    }
                    self.preview_loading = false;
                    match image {
                        Ok((picture, source)) => {
                            self.video_source = source;
                            self.preview_error = None;
                            self.preview_texture = Some(ctx.load_texture(
                                "poster_preview",
                                picture,
                                TextureOptions::LINEAR,
                            ));
                        }
                        Err(err) => {
                            self.preview_error = Some(err);
                            self.preview_texture = None;
                        }
                    }
                }
                BgEvent::DaemonStatus(res) => match *res {
                    Ok(report) => {
                        let before = self.daemon_status.as_ref().map(connected_names);
                        if before.as_ref() != Some(&connected_names(&report)) {
                            self.refresh_monitors();
                        }
                        if self
                            .wanted_mode
                            .is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(700))
                        {
                            self.wanted_mode = None;
                        }
                        self.starting = None;
                        self.daemon_status = Some(report);
                        self.daemon_error = None;
                    }
                    Err(err) => {
                        self.daemon_status = None;
                        self.daemon_error = Some(err);
                    }
                },
                BgEvent::CapabilitiesLoaded(caps) => self.capabilities = *caps,
                BgEvent::DiagnosticsLoaded(diag) => self.diagnostics = Some(*diag),
                BgEvent::Screens(result) => self.take_topology(*result),
                BgEvent::Apps(catalog) => {
                    self.apps_loading = false;
                    self.apps = Some(*catalog);
                }
                BgEvent::StartsAtLogin(on) => self.starts_at_login = Some(on),
                BgEvent::ServiceStarted(result) => {
                    self.starting = None;
                    if let Err(err) = result {
                        self.wanted_mode = None;
                        self.tell_error(
                            lang.t("Perdeon açılamadı.", "Perdeon could not be started."),
                            Some(err),
                        );
                    }
                }
                BgEvent::SetupFinished(result) => {
                    self.starting = None;
                    match result {
                        Ok(()) => self.tell(
                            NoticeKind::Success,
                            lang.t("Perdeon hazır.", "Perdeon is ready."),
                        ),
                        Err(err) => self.tell_error(
                            lang.t(
                                "Ayarlarınız kaydedildi, ancak son adım tamamlanamadı.",
                                "Your settings are saved, but the last step did not finish.",
                            ),
                            Some(err),
                        ),
                    }
                }
                BgEvent::GnomeExtensionInstalled(result) => match result {
                    Ok(capabilities) => {
                        self.capabilities = *capabilities;
                        self.permissions = Permissions::read(&self.capabilities);
                        if self.permissions.gnome == Some(GnomeExtension::Active) {
                            if self.daemon_status.is_some() {
                                self.reload_service(ctx);
                            }
                            self.tell(
                                NoticeKind::Success,
                                lang.t(
                                    "Eklenti çalışıyor. Posteriniz artık gösterilebilir.",
                                    "The extension is working. Your poster can be shown now.",
                                ),
                            );
                            continue;
                        }
                        self.tell(
                                NoticeKind::Success,
                                lang.t(
                                    "Eklenti kuruldu. Oturumu kapatıp açtığınızda çalışmaya başlar.",
                                    "The extension is installed. It starts working after you sign out and in again.",
                                ),
                            );
                    }
                    Err(err) => self.tell_error(
                        lang.t(
                            "Eklenti kurulamadı.",
                            "The extension could not be installed.",
                        ),
                        Some(err),
                    ),
                },
                BgEvent::ActionResult {
                    ok,
                    message,
                    detail,
                } => {
                    if !ok {
                        self.wanted_mode = None;
                        self.tell_error(&message, detail);
                    } else if !message.is_empty() {
                        self.tell(NoticeKind::Success, message);
                    }
                }
                BgEvent::RollbackDone(res) => self.rollback_done(*res, ctx),
                BgEvent::PickedFile { target, path } => {
                    if let Some(path) = path {
                        self.picked_file(target, path, ctx);
                    }
                }
                BgEvent::NoFilePicker(target) => {
                    let lang = self.lang;
                    let text = match target {
                        FilePickTarget::Background if !on_wayland() => lang.t(
                            "Dosya seçme penceresi açılamadı. Resmi veya videoyu bu pencereye sürükleyin.",
                            "The file picker could not open. Drag the picture or video onto this window.",
                        ),
                        _ => lang.t(
                            "Dosya seçme penceresi açılamadı. Yazılım merkezinden “Zenity” uygulamasını kurup yeniden deneyin.",
                            "The window for choosing files did not open. Install “Zenity” from the software center and try again.",
                        ),
                    };
                    self.tell_error(text, None);
                }
            }
        }
    }

    fn rollback_done(
        &mut self,
        result: Result<(Rollback, ipc_bridge::ReloadOutcome), String>,
        ctx: &egui::Context,
    ) {
        let lang = self.lang;
        let (rollback, reload) = match result {
            Ok(done) => done,
            Err(err) => {
                self.tell_error(
                    lang.t(
                        "Önceki ayarlar geri yüklenemedi.",
                        "The previous settings could not be restored.",
                    ),
                    Some(err),
                );
                return;
            }
        };
        self.saved_config = rollback.config.clone();
        self.config = rollback.config;
        self.sync_ui_fields_from_config(ctx);
        // Only the name: the folder is the one of the settings.
        let kept = rollback
            .kept
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| {
                format!(
                    " {} {}",
                    lang.t("Önceki hali:", "The replaced settings are in"),
                    name.to_string_lossy()
                )
            })
            .unwrap_or_default();
        let problem = match reload {
            ipc_bridge::ReloadOutcome::Failed(err) => Some(err),
            ipc_bridge::ReloadOutcome::Reloaded(problem) => problem,
            ipc_bridge::ReloadOutcome::DaemonStopped => None,
        };
        if problem.is_some() {
            let text = lang.t(
                "Önceki ayarlar geri yüklendi, ancak ekranlara uygulanamadı.",
                "The previous settings are back, but the screens could not follow them.",
            );
            self.tell_error(&format!("{text}{kept}"), problem);
        } else if rollback.changed {
            let text = lang.t(
                "Önceki ayarlar geri yüklendi.",
                "The previous settings are back.",
            );
            self.tell(NoticeKind::Success, format!("{text}{kept}"));
        } else {
            self.tell(
                NoticeKind::Info,
                lang.t(
                    "Ayarlar zaten yedektekiyle aynı.",
                    "The settings are already the ones from the backup.",
                ),
            );
        }
    }

    /// Size of the first poster screen, for a preview with its proportions.
    pub(super) fn target_preview_dims(&self) -> (u32, u32) {
        self.topology
            .as_ref()
            .and_then(|topology| resolve_roles(topology, &self.config).ok())
            .and_then(|roles| roles.poster_outputs.first()?.geometry)
            .map_or((1920, 1080), |g| (u32::from(g.width), u32::from(g.height)))
    }

    pub(super) fn refresh_monitors(&mut self) {
        self.take_topology(query_monitors_platform().map_err(|e| e.to_string()));
    }

    fn take_topology(&mut self, result: Result<ScreenTopology, String>) {
        self.last_screen_poll = Instant::now();
        match result {
            Ok(topology) => {
                self.topology_error = None;
                if self.topology.as_ref() == Some(&topology) {
                    return;
                }
                // Names stay known: macOS does not tell them for a mirrored screen.
                self.screen_labels.extend(model_names(&topology));
                self.topology = Some(topology);
                self.mark_preview_dirty();
            }
            Err(err) => self.topology_error = Some(err),
        }
    }

    pub(super) fn screen_list(&self) -> Vec<Screen> {
        screens(
            self.topology.as_ref(),
            &self.config,
            self.daemon_status
                .as_ref()
                .and_then(|s| Some(s.primary.as_ref()?.name.as_str())),
            &self.screen_labels,
            self.lang,
        )
    }

    pub(super) fn app_name(&self, process: &str) -> String {
        match &self.apps {
            Some(catalog) => catalog.name_of(process, self.lang),
            None => Catalog::default().name_of(process, self.lang),
        }
    }

    /// Notices what changes outside this window.
    fn poll(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(if self.starting.is_some() {
            60
        } else if ctx.input(|i| i.focused) {
            1
        } else {
            3
        });
        if self.last_daemon_poll.elapsed() >= every {
            self.poll_daemon_async(ctx.clone());
        }
        // The running Perdeon reports a new screen. Without it, or with one screen only, look here.
        let alone = self.daemon_status.is_none() || self.screen_list().len() < 2;
        if alone && self.last_screen_poll.elapsed() >= Duration::from_secs(3) {
            self.last_screen_poll = Instant::now();
            self.in_background(ctx, || {
                BgEvent::Screens(Box::new(
                    query_monitors_platform().map_err(|e| e.to_string()),
                ))
            });
        }
        if self.last_permission_check.elapsed() >= Duration::from_secs(1) {
            self.last_permission_check = Instant::now();
            let now = Permissions::read(&self.capabilities);
            if self.permissions.accessibility == Some(false)
                && now.accessibility == Some(true)
                && self.config.general.pointer_guard.uses_permission()
            {
                // The running Perdeon tries an event tap again only when it sets up the screens.
                if self.daemon_status.is_some() {
                    self.reload_service(ctx);
                    self.permission_came = Some(Instant::now());
                }
                self.tell(
                    NoticeKind::Success,
                    self.lang.t(
                        "İzin verildi. Sıkı imleç koruması artık çalışabilir.",
                        "Permission granted. The strict pointer guard can work now.",
                    ),
                );
            }
            self.permissions = now;
        }
        // macOS can keep the answer from before for a program that was already running.
        if self
            .permission_came
            .is_some_and(|came| came.elapsed() >= Duration::from_secs(5))
        {
            self.permission_came = None;
            if self.pointer_is_held() && self.daemon_status.as_ref().is_some_and(lacks_event_tap) {
                self.restart_service(ctx);
            }
        }
        if cfg!(target_os = "macos") {
            self.leave_the_poster_screen(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// The poster covers every window on its screen. This one is needed to end it, so it moves over.
    /// On the other systems the running Perdeon moves windows away.
    fn leave_the_poster_screen(&self, ctx: &egui::Context) {
        let Some(status) = &self.daemon_status else {
            return;
        };
        let covers = status.mode == EffectiveMode::Poster
            && status.protection_mode == ProtectionMode::Strict;
        let window = ctx.input(|i| i.viewport().outer_rect);
        if let (true, Some(window)) = (covers, window) {
            let posters = status.poster_outputs.iter().filter_map(|o| o.geometry);
            let own = status.primary.as_ref().and_then(|o| o.geometry);
            if let Some(place) = own.and_then(|own| place_beside_poster(window, own, posters)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(place));
            }
        }
    }
}

/// Where a window belongs that lies on a poster screen, or nothing if it does not.
fn place_beside_poster(
    window: egui::Rect,
    own: Rect,
    posters: impl IntoIterator<Item = Rect>,
) -> Option<egui::Pos2> {
    let area = |r: Rect| {
        egui::Rect::from_min_size(
            egui::pos2(f32::from(r.x), f32::from(r.y)),
            egui::vec2(f32::from(r.width), f32::from(r.height)),
        )
    };
    let own = area(own);
    let hidden = posters
        .into_iter()
        .map(area)
        .any(|poster| poster != own && poster.contains(window.center()));
    hidden.then(|| {
        let room = (own.size() - window.size()).max(egui::Vec2::ZERO);
        own.min + room / 2.0
    })
}

/// Whether the running Perdeon shows a poster and should hold the pointer strictly, but does not.
fn lacks_event_tap(status: &StatusReport) -> bool {
    status.mode == EffectiveMode::Poster
        && status.poster_outputs.iter().any(|o| o.connected)
        && status.jail.policy != PointerPolicy::Disabled
        && status.jail.backend != JailBackendKind::MacOsEventTap
}

/// Whether nobody has set up Perdeon yet: no settings, or the untouched example of the installer.
pub(super) fn is_first_start(config_path: &Path) -> bool {
    match std::fs::read(config_path) {
        Ok(content) => content == crate::install::EXAMPLE_CONFIG.as_bytes(),
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

fn connected_names(status: &StatusReport) -> Vec<String> {
    status
        .primary
        .iter()
        .chain(&status.poster_outputs)
        .filter(|o| o.connected)
        .map(|o| format!("{} {:?}", o.name, o.geometry))
        .collect()
}

/// Starts Perdeon in the background unless it runs, and waits until it answers.
fn bring_up(config_path: &Path) -> Result<(), String> {
    if ipc_bridge::fetch_status().is_ok() {
        return Ok(());
    }
    crate::service::start(config_path).map_err(|e| format!("{e:#}"))?;
    let mut last = String::new();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(250));
        match ipc_bridge::fetch_status() {
            Ok(_) => return Ok(()),
            Err(err) => last = err,
        }
    }
    Err(last)
}

fn reload_result(outcome: ipc_bridge::ReloadOutcome, message: String, lang: Lang) -> BgEvent {
    let problem = match outcome {
        ipc_bridge::ReloadOutcome::Reloaded(None) | ipc_bridge::ReloadOutcome::DaemonStopped => {
            return BgEvent::ActionResult {
                ok: true,
                message,
                detail: None,
            }
        }
        ipc_bridge::ReloadOutcome::Reloaded(Some(problem)) => problem,
        ipc_bridge::ReloadOutcome::Failed(err) => err,
    };
    BgEvent::ActionResult {
        ok: false,
        message: lang
            .t(
                "Ayarlar kaydedildi, ancak ekranlara uygulanamadı.",
                "The settings are saved, but the screens could not follow them.",
            )
            .to_owned(),
        detail: Some(problem),
    }
}

impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_bg_events(ctx);
        self.poll_updates(ctx);
        self.poll(ctx);
        self.fit_to_screen(ctx);
        if self.preview_dirty {
            if let Some(at) = self.preview_debounce_at {
                if Instant::now() >= at {
                    self.trigger_preview_render(ctx);
                } else {
                    ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
                }
            }
        }

        if let Some(setup) = self.setup.take() {
            self.setup = self.setup_view(setup, ctx);
        } else {
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) && self.is_dirty()
            {
                self.save_and_apply(ctx, false);
            }
            self.update_banner(ctx);
            self.navigation(ctx);
            if self.manual_draft && self.is_dirty() {
                self.save_bar(ctx);
            }
            self.content(ctx);
        }
        self.notice_view(ctx);
        self.autosave(ctx);
        self.only_window.all_saved.store(
            self.setup.is_none() && !self.is_dirty(),
            std::sync::atomic::Ordering::Relaxed,
        );
        // A change made just before the window closes must not get lost in the pause of `autosave`.
        if ctx.input(|i| i.viewport().close_requested()) && self.autosave.is_some() {
            let written = self
                .config
                .validate_new_files(&self.saved_config)
                .and_then(|()| {
                    self.config
                        .save_changes_since(&self.saved_config, &self.config_path)
                });
            if written.is_ok() {
                let _ = ipc_bridge::send_reload_detailed();
            }
        }
    }
}

impl SettingsApp {
    pub(super) fn go_to(&mut self, page: Page, ctx: &egui::Context) {
        self.page = page;
        match page {
            Page::Displays => self.refresh_monitors(),
            Page::Automatic => self.load_apps(ctx),
            Page::Capabilities => self.refresh_capabilities_async(ctx),
            Page::Service => self.refresh_diagnostics_async(ctx),
            _ => {}
        }
    }

    fn navigation(&mut self, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        let simple = [
            (Page::Home, lang.t("Ana ekran", "Home")),
            (Page::Poster, "Poster"),
            (
                Page::Automatic,
                lang.t("Otomatik geçiş", "Automatic switching"),
            ),
            (Page::Settings, lang.t("Ayarlar", "Settings")),
        ];
        let advanced = [
            (
                Page::Displays,
                lang.t("Ekranlar ve imleç", "Screens and pointer"),
            ),
            (
                Page::Triggers,
                lang.t("Otomasyon kuralları", "Automation rules"),
            ),
            (
                Page::Profiles,
                lang.t("Profiller ve yedek", "Profiles and backup"),
            ),
            (
                Page::Capabilities,
                lang.t("Sistem desteği", "System support"),
            ),
            (
                Page::Service,
                lang.t("Servis ve tanılama", "Service and diagnostics"),
            ),
        ];
        let in_advanced = self.page.is_advanced();
        let items: &[(Page, &str)] = if in_advanced { &advanced } else { &simple };
        let switch = if in_advanced {
            (
                Page::Settings,
                lang.t("Gelişmiş ayarlardan çık", "Leave advanced settings"),
            )
        } else {
            (
                Page::Displays,
                lang.t("Gelişmiş ayarlar", "Advanced settings"),
            )
        };
        let frame = Frame::none().fill(p.surface);
        let mut target = None;

        if ctx.screen_rect().width() < NARROW {
            egui::TopBottomPanel::top("nav_top")
                .frame(frame.inner_margin(Margin::symmetric(12.0, 8.0)))
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        for (page, label) in items {
                            if nav_item(ui, p, label, self.page == *page, 0.0) {
                                target = Some(*page);
                            }
                        }
                        if nav_link(ui, p, switch.1) {
                            target = Some(switch.0);
                        }
                    });
                });
        } else {
            egui::SidePanel::left("nav_side")
                .resizable(false)
                .exact_width(212.0)
                .frame(frame.inner_margin(Margin::symmetric(12.0, 20.0)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        heading(
                            ui,
                            p,
                            18.0,
                            if in_advanced {
                                lang.t("Gelişmiş ayarlar", "Advanced settings")
                            } else {
                                "Perdeon"
                            },
                        );
                    });
                    ui.add_space(12.0);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let width = ui.available_width();
                    for (page, label) in items {
                        if nav_item(ui, p, label, self.page == *page, width) {
                            target = Some(*page);
                        }
                    }
                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        if nav_link(ui, p, switch.1) {
                            target = Some(switch.0);
                        }
                    });
                });
        }
        if let Some(page) = target {
            self.go_to(page, ctx);
        }
    }

    /// Only the technical pages need a save button; the simple ones save by themselves.
    fn save_bar(&mut self, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        egui::TopBottomPanel::bottom("save_bar")
            .frame(
                Frame::none()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(24.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if crate::gui::widgets::primary_button(
                        ui,
                        p,
                        lang.t("Kaydet ve uygula", "Save and apply"),
                    )
                    .clicked()
                    {
                        self.save_and_apply(ctx, false);
                    }
                    if plain_button(ui, lang.t("Vazgeç", "Discard")).clicked() {
                        self.revert_changes(ctx);
                    }
                    ui.label(
                        RichText::new(lang.t(
                            "Kaydedilmemiş değişiklikler var.",
                            "There are unsaved changes.",
                        ))
                        .color(p.text_secondary),
                    );
                });
            });
    }

    fn content(&mut self, ctx: &egui::Context) {
        let p = self.palette;
        let margin = if ctx.screen_rect().width() < NARROW {
            16.0
        } else {
            28.0
        };
        egui::CentralPanel::default()
            .frame(Frame::none().fill(p.canvas))
            .show(ctx, |ui| {
                // The margin is inside, so that the scroll bar stands at the edge of the window.
                let page = Frame::none().inner_margin(Margin::symmetric(margin, 0.0));
                scroll_page(ui)
                    .id_salt(("page", self.page as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        page.show(ui, |ui| {
                            ui.add_space(24.0);
                            ui.set_max_width(ui.available_width().min(860.0));
                            match self.page {
                                Page::Home => self.home_page(ui, ctx),
                                Page::Poster => self.poster_page(ui, ctx),
                                Page::Automatic => self.automatic_page(ui, ctx),
                                Page::Settings => self.settings_page(ui, ctx),
                                Page::Displays => self.render_displays_tab(ui, p),
                                Page::Triggers => self.render_triggers_tab(ui, p),
                                Page::Profiles => self.profiles_page(ui, ctx),
                                Page::Capabilities => {
                                    let mut refresh = false;
                                    render_capabilities_tab(
                                        ui,
                                        p,
                                        self.lang,
                                        &self.capabilities,
                                        &mut refresh,
                                    );
                                    if refresh {
                                        self.refresh_capabilities_async(ctx);
                                    }
                                }
                                Page::Service => self.service_page(ui, ctx),
                            }
                            follow_focus(ui);
                            // Room for the notice, so that it hides nothing at the end of a page.
                            ui.add_space(72.0);
                        });
                    });
            });
    }

    fn profiles_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let diff = ipc_bridge::compute_pending_diff(&self.saved_config, &self.config);
        let has_backup = config_backup_path(&self.config_path).is_file();
        match render_profiles_and_diff_tab(
            ui,
            self.palette,
            lang,
            &mut self.config,
            &mut self.new_profile_name,
            &diff,
            has_backup,
        ) {
            ProfileTabAction::None => {}
            ProfileTabAction::ApplyProfile(name) => match self.config.with_profile_applied(&name) {
                Ok(next) => {
                    self.config = next;
                    self.sync_ui_fields_from_config(ctx);
                }
                Err(err) => self.tell_error(
                    lang.t("Profil yüklenemedi.", "The profile could not be loaded."),
                    Some(err.to_string()),
                ),
            },
            ProfileTabAction::RollbackFromBackup => self.run_rollback_async(ctx),
            ProfileTabAction::Export => self.open_file_picker(FilePickTarget::ExportConfig, ctx),
            ProfileTabAction::Import => self.open_file_picker(FilePickTarget::ImportConfig, ctx),
        }
    }

    fn service_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match render_service_tab(
            ui,
            ctx,
            self.palette,
            self.lang,
            &self.config_path,
            self.daemon_status.as_ref(),
            self.daemon_error.as_deref(),
            self.diagnostics.as_ref(),
        ) {
            ServiceTabAction::None => {}
            #[cfg(target_os = "linux")]
            ServiceTabAction::SystemdAction(verb) => self.run_systemd_action(verb, ctx),
            ServiceTabAction::Start => self.run_service(ctx, None),
            ServiceTabAction::QuitDaemon => self.quit_service(ctx),
            ServiceTabAction::ExportPreview => {
                self.open_file_picker(FilePickTarget::ExportPreview, ctx);
            }
            ServiceTabAction::RefreshDiagnostics => self.refresh_diagnostics_async(ctx),
        }
    }

    /// The last thing that happened, above the page. It floats, so the page does not move under the
    /// pointer; the shadow says so.
    fn notice_view(&mut self, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        let Some(notice) = &mut self.notice else {
            return;
        };
        let passing = notice.kind != NoticeKind::Error;
        if passing && notice.since.elapsed() >= Duration::from_secs(4)
            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.notice = None;
            return;
        }
        let color = match notice.kind {
            NoticeKind::Info => p.text_secondary,
            NoticeKind::Success => p.status_ok,
            NoticeKind::Error => p.status_err,
        };
        let mut close = false;
        let width = (ctx.screen_rect().width() - 48.0).min(560.0);
        egui::Area::new("notice".into())
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -20.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, color))
                    .rounding(Rounding::same(10.0))
                    .shadow(egui::Shadow {
                        offset: Vec2::new(0.0, 4.0),
                        blur: 16.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }),
                    })
                    .inner_margin(Margin::symmetric(16.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_max_width(width);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&notice.text).size(14.0).color(p.text_primary));
                            if notice.detail.is_some()
                                && ui.button(lang.t("Ayrıntı", "Details")).clicked()
                            {
                                notice.show_detail = !notice.show_detail;
                            }
                            if !passing && ui.button(lang.t("Kapat", "Close")).clicked() {
                                close = true;
                            }
                        });
                        if let (true, Some(detail)) = (notice.show_detail, &notice.detail) {
                            ui.label(RichText::new(detail).size(12.5).color(p.text_secondary));
                        }
                    });
            });
        if close {
            self.notice = None;
        }
    }
}

/// `width` 0 makes the button as wide as its text.
fn nav_item(ui: &mut egui::Ui, p: Palette, label: &str, active: bool, width: f32) -> bool {
    let (color, family) = if active {
        (p.accent_text, heading_font())
    } else {
        (p.text_primary, egui::FontFamily::Proportional)
    };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::new(14.5, family), color);
    let size = Vec2::new(width.max(text.size().x + 24.0), 36.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label)
    });
    let rounding = Rounding::same(6.0);
    if active {
        ui.painter().rect_filled(rect, rounding, p.accent);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, rounding, p.surface_subtle);
    }
    let at = rect.left_center() + Vec2::new(12.0, -text.size().y / 2.0);
    ui.painter().galley(at, text, color);
    focus_ring(ui, &response, p, 6.0);
    response.clicked()
}

fn nav_link(ui: &mut egui::Ui, p: Palette, label: &str) -> bool {
    let response = ui.add(
        egui::Button::new(RichText::new(label).size(13.0).color(p.text_secondary))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(Vec2::new(0.0, 36.0)),
    );
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            Rounding::same(6.0),
            Stroke::new(1.0_f32, p.border),
        );
    }
    focus_ring(ui, &response, p, 6.0);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i16, y: i16) -> Rect {
        Rect {
            x,
            y,
            width: 1920,
            height: 1080,
        }
    }

    fn window(x: f32, y: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(920.0, 680.0))
    }

    #[test]
    fn the_window_leaves_only_the_screen_that_the_poster_covers() {
        let own = screen(0, 0);
        let poster = screen(1920, 0);

        assert_eq!(
            place_beside_poster(window(100.0, 50.0), own, [poster]),
            None
        );
        assert_eq!(
            place_beside_poster(window(2100.0, 50.0), own, [poster]),
            Some(egui::pos2(500.0, 200.0))
        );
        // Most of the window is still on the own screen.
        assert_eq!(
            place_beside_poster(window(1400.0, 50.0), own, [poster]),
            None
        );
        // A screen to the left has negative places.
        assert_eq!(
            place_beside_poster(window(-1500.0, 50.0), own, [screen(-1920, 0)]),
            Some(egui::pos2(500.0, 200.0))
        );
        assert_eq!(place_beside_poster(window(2100.0, 50.0), own, []), None);
    }
}
