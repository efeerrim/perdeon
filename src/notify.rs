use tokio::sync::mpsc;
#[cfg(all(target_os = "linux", feature = "tray"))]
use tracing::info;
#[cfg(target_os = "linux")]
use tracing::{debug, warn};

#[cfg(target_os = "linux")]
use crate::config::messages_in_turkish;
use crate::core::types::{ControlMode, EffectiveMode};
use crate::ipc::DaemonCommand;

/// What the other screen shows, for the notification and the icon beside the clock.
pub fn state_text(turkish: bool, mode: EffectiveMode) -> &'static str {
    match (mode, turkish) {
        (EffectiveMode::Poster, true) => "Poster görünüyor",
        (EffectiveMode::Poster, false) => "The poster is showing",
        (EffectiveMode::Mirror, true) => "Ekranınız paylaşılıyor",
        (EffectiveMode::Mirror, false) => "Your screen is being shared",
    }
}

#[cfg(feature = "gui")]
pub fn update_label(turkish: bool) -> Option<&'static str> {
    Some(match (turkish, crate::updates::badge()?) {
        (true, false) => "Yeni sürüm var",
        (true, true) => "Güncelleme hazır",
        (false, false) => "Update available",
        (false, true) => "Update ready",
    })
}

pub fn tray_title(turkish: bool, mode: EffectiveMode) -> String {
    let title = format!("Perdeon: {}", state_text(turkish, mode));
    #[cfg(feature = "gui")]
    if mode == EffectiveMode::Poster {
        if let Some(update) = update_label(turkish) {
            return format!("{title} · {update}");
        }
    }
    title
}

#[cfg(all(feature = "gui", target_os = "linux"))]
pub fn announce_update(conn: Option<&zbus::Connection>, ready: bool) {
    let conn = conn.cloned();
    let message = match (messages_in_turkish(), ready) {
        (true, false) => "Yeni bir sürüm var. Değişiklikleri Ayarlar'da görebilirsiniz.",
        (true, true) => "Güncelleme hazır. Paylaşım bitince dosyayı Ayarlar'dan açabilirsiniz.",
        (false, false) => "An update is available. See what's new in Settings.",
        (false, true) => "Your update is ready. Open Settings when you want to install.",
    };
    tokio::spawn(async move {
        desktop_message(conn.as_ref(), "Perdeon", message).await;
    });
}

/// Sends optional desktop notification on mode changes (`ui.notify = true`).
#[cfg(target_os = "linux")]
pub async fn send_mode_notification(
    enabled: bool,
    conn: Option<&zbus::Connection>,
    mode: EffectiveMode,
    control: ControlMode,
) {
    if !enabled {
        return;
    }

    let turkish = messages_in_turkish();
    let summary = state_text(turkish, mode);
    let body = match (mode, control.is_auto(), turkish) {
        (EffectiveMode::Poster, true, true) => {
            "Uygulama kapandı. Karşı ekran yeniden posterinizi gösteriyor."
        }
        (EffectiveMode::Poster, true, false) => {
            "The app was closed. The other screen shows your poster again."
        }
        (EffectiveMode::Mirror, true, true) => {
            "Seçtiğiniz bir uygulama açıldı. Karşı ekran sizin gördüğünüzü gösteriyor."
        }
        (EffectiveMode::Mirror, true, false) => {
            "An app you chose has opened. The other screen shows what you see."
        }
        (EffectiveMode::Poster, false, true) => "Karşı ekran posterinizi gösteriyor.",
        (EffectiveMode::Poster, false, false) => "The other screen shows your poster.",
        (EffectiveMode::Mirror, false, true) => "Karşı ekran sizin gördüğünüzü gösteriyor.",
        (EffectiveMode::Mirror, false, false) => "The other screen shows what you see.",
    };

    desktop_message(conn, summary, body).await;
}

#[cfg(target_os = "linux")]
async fn desktop_message(conn: Option<&zbus::Connection>, summary: &str, body: &str) {
    #[cfg(feature = "notify")]
    {
        let _ = conn;
        if let Err(err) = notify_rust::Notification::new()
            .appname("Perdeon")
            .summary(summary)
            .body(body)
            .icon("perdeon")
            .timeout(notify_rust::Timeout::Milliseconds(3000))
            .show()
        {
            debug!(error = %err, "Masaüstü bildirimi gönderilemedi");
        }
    }

    #[cfg(not(feature = "notify"))]
    {
        if let Some(conn) = conn {
            let empty_actions: Vec<&str> = Vec::new();
            let empty_hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> =
                std::collections::HashMap::new();
            let res = conn
                .call_method(
                    Some("org.freedesktop.Notifications"),
                    "/org/freedesktop/Notifications",
                    Some("org.freedesktop.Notifications"),
                    "Notify",
                    &(
                        "Perdeon",
                        0u32,
                        "perdeon",
                        summary,
                        body,
                        empty_actions,
                        empty_hints,
                        3000i32,
                    ),
                )
                .await;
            if let Err(err) = res {
                debug!(error = %err, "org.freedesktop.Notifications bildirimi gönderilemedi");
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub async fn send_mode_notification(
    _enabled: bool,
    _conn: Option<&()>,
    _mode: EffectiveMode,
    _control: ControlMode,
) {
}

/// Optional system tray controller (StatusNotifierItem on Linux `--features tray`).
pub struct TrayController {
    #[cfg(all(target_os = "linux", feature = "tray"))]
    handle: Option<ksni::Handle<PerdeonTray>>,
    #[cfg(not(all(target_os = "linux", feature = "tray")))]
    _unused: (),
}

impl TrayController {
    pub async fn start(
        enabled: bool,
        cmd_tx: mpsc::Sender<DaemonCommand>,
        mode: EffectiveMode,
        control: ControlMode,
    ) -> Self {
        if !enabled {
            return Self {
                #[cfg(all(target_os = "linux", feature = "tray"))]
                handle: None,
                #[cfg(not(all(target_os = "linux", feature = "tray")))]
                _unused: (),
            };
        }

        #[cfg(all(target_os = "linux", feature = "tray"))]
        {
            use ksni::TrayMethods;
            let tray = PerdeonTray {
                cmd_tx,
                mode,
                control,
            };
            match tray.spawn().await {
                Ok(handle) => {
                    info!("StatusNotifierItem sistem tepsisi başlatıldı");
                    Self {
                        handle: Some(handle),
                    }
                }
                Err(err) => {
                    warn!(error = %err, "Sistem tepsisi başlatılamadı; tepsisiz devam ediliyor");
                    Self { handle: None }
                }
            }
        }

        #[cfg(not(all(target_os = "linux", feature = "tray")))]
        {
            let _ = (cmd_tx, mode, control);
            #[cfg(target_os = "linux")]
            warn!(
                "ui.tray = true yapılandırıldı ancak bu derleme `tray` özelliği kapalı derlenmiş (`cargo build --features tray` gerekir)"
            );
            Self { _unused: () }
        }
    }

    pub async fn update(&self, mode: EffectiveMode, control: ControlMode) {
        #[cfg(all(target_os = "linux", feature = "tray"))]
        if let Some(handle) = &self.handle {
            let _ = handle
                .update(|tray| {
                    tray.mode = mode;
                    tray.control = control;
                })
                .await;
        }
        #[cfg(not(all(target_os = "linux", feature = "tray")))]
        {
            let _ = (mode, control);
        }
    }

    pub async fn shutdown(self) {
        #[cfg(all(target_os = "linux", feature = "tray"))]
        if let Some(handle) = self.handle {
            handle.shutdown().await;
        }
    }
}

#[cfg(all(target_os = "linux", feature = "tray"))]
struct PerdeonTray {
    cmd_tx: mpsc::Sender<DaemonCommand>,
    mode: EffectiveMode,
    control: ControlMode,
}

#[cfg(all(target_os = "linux", feature = "tray"))]
impl ksni::Tray for PerdeonTray {
    fn id(&self) -> String {
        "perdeon".to_string()
    }

    fn icon_name(&self) -> String {
        match self.mode {
            EffectiveMode::Poster => "video-display".to_string(),
            EffectiveMode::Mirror => "preferences-desktop-display".to_string(),
        }
    }

    fn title(&self) -> String {
        tray_title(messages_in_turkish(), self.mode)
    }

    /// A click on the icon. The menu is on the other mouse button.
    fn activate(&mut self, _x: i32, _y: i32) {
        open_window();
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use crate::core::types::RequestedMode;
        use ksni::menu::*;

        let labels = perdeon_native::tray_menu_labels(messages_in_turkish());
        let selected = match self.control {
            ControlMode::ManualPoster => 0,
            ControlMode::ManualMirror => 1,
            ControlMode::Auto => 2,
        };
        let option = |label: &str| RadioItem {
            label: label.into(),
            ..Default::default()
        };

        vec![
            RadioGroup {
                selected,
                select: Box::new(|this: &mut Self, idx| {
                    let req = match idx {
                        0 => RequestedMode::Poster,
                        1 => RequestedMode::Mirror,
                        _ => RequestedMode::Auto,
                    };
                    let (tx, _rx) = tokio::sync::oneshot::channel();
                    let _ = this.cmd_tx.try_send(DaemonCommand::SetMode {
                        mode: req,
                        reply: tx,
                    });
                }),
                options: vec![
                    option(labels.poster),
                    option(labels.mirror),
                    option(labels.auto),
                ],
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: labels.settings.into(),
                activate: Box::new(|_: &mut Self| open_window()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: labels.quit.into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.cmd_tx.try_send(DaemonCommand::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(all(target_os = "linux", feature = "tray"))]
fn open_window() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    match std::process::Command::new(exe).arg("settings").spawn() {
        // Collects the exit status, so that a closed window is not left as a zombie.
        Ok(mut window) => {
            std::thread::spawn(move || {
                let _ = window.wait();
            });
        }
        Err(err) => warn!(error = %err, "Perdeon penceresi açılamadı"),
    }
}
