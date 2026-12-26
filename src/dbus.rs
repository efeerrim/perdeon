use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use zbus::object_server::SignalEmitter;
use zbus::{fdo, interface, Connection};

use crate::core::control::{ApiError, ErrorCode};
use crate::core::types::{ControlMode, EffectiveMode, RequestedMode};
use crate::ipc::{
    answer_limit, is_isolated_instance, mode_error, still_stopping, DaemonCommand, QUIT_LIMIT,
};

pub const DBUS_SERVICE: &str = "tr.perdeon.PerDeon";
pub const DBUS_PATH: &str = "/tr/perdeon/PerDeon";
pub const DBUS_INTERFACE: &str = "tr.perdeon.PerDeon";

#[derive(Debug, Clone)]
struct DbusCachedState {
    mode: String,
    auto: bool,
}

/// `tr.perdeon.PerDeon` D-Bus nesnesi.
/// İç durum `std::sync::RwLock` ile korunur; böylece aktif bir D-Bus metot çağrısı sürerken
/// `InterfaceRef::get_mut()` bekleyip kilitlenme (deadlock) oluşmaz.
pub struct PerdeonDbus {
    cmd_tx: mpsc::Sender<DaemonCommand>,
    cached: Arc<RwLock<DbusCachedState>>,
}

impl PerdeonDbus {
    pub fn new(
        cmd_tx: mpsc::Sender<DaemonCommand>,
        mode: EffectiveMode,
        control: ControlMode,
    ) -> Self {
        Self {
            cmd_tx,
            cached: Arc::new(RwLock::new(DbusCachedState {
                mode: mode.as_str().to_string(),
                auto: control.is_auto(),
            })),
        }
    }

    pub fn update_cached(&self, mode: EffectiveMode, control: ControlMode) -> (bool, bool) {
        let mut guard = self
            .cached
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let new_mode = mode.as_str();
        let mode_changed = guard.mode != new_mode;
        if mode_changed {
            guard.mode = new_mode.to_string();
        }
        let new_auto = control.is_auto();
        let auto_changed = guard.auto != new_auto;
        if auto_changed {
            guard.auto = new_auto;
        }
        (mode_changed, auto_changed)
    }
}

#[interface(name = "tr.perdeon.PerDeon")]
impl PerdeonDbus {
    async fn set_mode(&self, mode: String) -> fdo::Result<()> {
        let parsed = RequestedMode::parse(&mode).map_err(fdo::Error::InvalidArgs)?;
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::SetMode {
                mode: parsed,
                reply: tx,
            })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn get_status(&self) -> fdo::Result<String> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::GetStatus { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn toggle(&self) -> fdo::Result<String> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::Toggle { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn session_started(&self) -> fdo::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::SessionStarted { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn session_ended(&self) -> fdo::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::SessionEnded { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn confirm_mirror(&self) -> fdo::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::ConfirmMirror { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map_err(fdo::Error::Failed)
    }

    async fn reload(&self) -> fdo::Result<()> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(DaemonCommand::Reload { reply: tx })
            .await
            .map_err(|_| fdo::Error::Failed("Daemon komut kanalı kapalı".into()))?;
        rx.await
            .map_err(|_| fdo::Error::Failed("Daemon yanıt vermedi".into()))?
            .map(|_warning| ())
            .map_err(fdo::Error::Failed)
    }

    async fn quit(&self) -> fdo::Result<()> {
        let _ = self.cmd_tx.send(DaemonCommand::Quit).await;
        Ok(())
    }

    #[zbus(property)]
    async fn mode(&self) -> String {
        self.cached
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .mode
            .clone()
    }

    #[zbus(property)]
    async fn auto(&self) -> bool {
        self.cached.read().unwrap_or_else(|p| p.into_inner()).auto
    }

    #[zbus(property)]
    async fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    #[zbus(signal, name = "ModeChanged")]
    pub async fn emit_mode_changed(emitter: &SignalEmitter<'_>, mode: &str) -> zbus::Result<()>;
}

/// Oturum D-Bus bağlantısını açar, nesneyi yayımlar ve `tr.perdeon.PerDeon` adını tekil olarak alır.
pub async fn start_dbus_service(
    cmd_tx: mpsc::Sender<DaemonCommand>,
    initial_mode: EffectiveMode,
    initial_control: ControlMode,
) -> Result<Connection> {
    // The plain connection still delivers screen lock events. Not even asking for the name matters:
    // Perdeon 0.2.0 lets anyone take it, and does not get it back afterwards.
    if is_isolated_instance() {
        return Connection::session()
            .await
            .context("Oturum D-Bus bağlantısı kurulamadı (DBUS_SESSION_BUS_ADDRESS etkin mi?)");
    }
    let iface = PerdeonDbus::new(cmd_tx, initial_mode, initial_control);
    let conn = zbus::connection::Builder::session()
        .context("Oturum D-Bus bağlantısı kurulamadı (DBUS_SESSION_BUS_ADDRESS etkin mi?)")?
        .serve_at(DBUS_PATH, iface)
        .context("D-Bus nesne yolu kaydedilemedi")?
        // zbus replaces the current owner by default, and lets the next one replace us.
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .name(DBUS_SERVICE)
        .map_err(|e| match e {
            zbus::Error::NameTaken => anyhow::anyhow!(
                "Perdeon D-Bus üzerinde zaten çalışıyor ({DBUS_SERVICE} başka bir süreç tarafından tutuluyor)."
            ),
            other => anyhow::anyhow!("D-Bus servis adı ({DBUS_SERVICE}) alınamadı: {other}"),
        })?
        .build()
        .await
        .map_err(|e| match e {
            zbus::Error::NameTaken => anyhow::anyhow!(
                "Perdeon D-Bus üzerinde zaten çalışıyor ({DBUS_SERVICE} başka bir süreç tarafından tutuluyor)."
            ),
            other => anyhow::anyhow!("D-Bus bağlantısı başlatılamadı: {other}"),
        })?;
    Ok(conn)
}

/// Etkin mod veya kontrol politikası değiştiğinde D-Bus özellik ve `ModeChanged` sinyallerini yayımlar.
pub async fn broadcast_state_change(conn: &Connection, mode: EffectiveMode, control: ControlMode) {
    let Ok(iface_ref) = conn
        .object_server()
        .interface::<_, PerdeonDbus>(DBUS_PATH)
        .await
    else {
        return;
    };
    let iface = iface_ref.get().await;
    let (mode_changed, auto_changed) = iface.update_cached(mode, control);
    let emitter = iface_ref.signal_emitter();
    if mode_changed {
        let _ = iface.mode_changed(emitter).await;
        let _ = PerdeonDbus::emit_mode_changed(emitter, mode.as_str()).await;
    }
    if auto_changed {
        let _ = iface.auto_changed(emitter).await;
    }
}

/// CLI istemci tarafı D-Bus proxy'si.
#[zbus::proxy(
    interface = "tr.perdeon.PerDeon",
    default_service = "tr.perdeon.PerDeon",
    default_path = "/tr/perdeon/PerDeon"
)]
pub trait PerdeonClient {
    fn set_mode(&self, mode: &str) -> zbus::Result<()>;
    fn get_status(&self) -> zbus::Result<String>;
    fn toggle(&self) -> zbus::Result<String>;
    fn session_started(&self) -> zbus::Result<()>;
    fn session_ended(&self) -> zbus::Result<()>;
    fn confirm_mirror(&self) -> zbus::Result<()>;
    fn reload(&self) -> zbus::Result<()>;
    fn quit(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn mode(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn auto(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn version(&self) -> zbus::Result<String>;
}

/// Çalışan Perdeon daemon'ına D-Bus istemcisi olarak bağlanır; daemon yoksa anlaşılır Türkçe hata döner.
pub async fn connect_client() -> Result<PerdeonClientProxy<'static>> {
    let conn = Connection::session()
        .await
        .context("Oturum D-Bus bağlantısı kurulamadı (DBUS_SESSION_BUS_ADDRESS etkin mi?)")?;

    let dbus_proxy = fdo::DBusProxy::new(&conn)
        .await
        .context("D-Bus ana servisine ulaşılamadı")?;

    let has_owner = dbus_proxy
        .name_has_owner(DBUS_SERVICE.try_into().context("Geçersiz D-Bus adı")?)
        .await
        .unwrap_or(false);

    if !has_owner {
        bail!(
            "Perdeon arka plan servisi çalışmıyor ({DBUS_SERVICE} bulunamadı). Başlatmak için: perdeon daemon veya systemctl --user start perdeon.service"
        );
    }

    PerdeonClientProxy::new(&conn)
        .await
        .context("Perdeon D-Bus istemcisi oluşturulamadı")
}

/// Runs `method` on the daemon that owns the session bus name, for a daemon without a control socket
/// (Perdeon 0.2.0). Returns `None` when there is no such daemon.
pub async fn call_name_owner(method: &str, params: &Value) -> Option<Result<Value, ApiError>> {
    let proxy = tokio::time::timeout(Duration::from_secs(5), connect_client())
        .await
        .ok()?
        .ok()?;
    let limit = answer_limit(method);
    let answer = tokio::time::timeout(limit, call_proxy(&proxy, method, params)).await;
    Some(answer.unwrap_or_else(|_| {
        Err(ApiError::new(
            ErrorCode::InternalError,
            format!(
                "Perdeon daemon is not responding ({DBUS_SERVICE}): no answer to `{method}` within {} s",
                limit.as_secs()
            ),
        )
        .with_hint("Restart it with `systemctl --user restart perdeon.service`"))
    }))
}

/// [`IpcClient::quit`](crate::ipc::IpcClient::quit) for such a daemon. It gives up the bus name when
/// it has restored the layout.
pub async fn quit_name_owner() -> Option<Result<(), ApiError>> {
    let deadline = tokio::time::Instant::now() + QUIT_LIMIT;
    if let Err(err) = call_name_owner("quit", &Value::Null).await? {
        return Some(Err(err));
    }
    while connect_client().await.is_ok() {
        if tokio::time::Instant::now() >= deadline {
            return Some(Err(still_stopping(DBUS_SERVICE, QUIT_LIMIT)));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Some(Ok(()))
}

async fn call_proxy(
    proxy: &PerdeonClientProxy<'_>,
    method: &str,
    params: &Value,
) -> Result<Value, ApiError> {
    let done = |()| Value::Null;
    let reply = match method {
        "set_mode" => proxy
            .set_mode(params["mode"].as_str().unwrap_or_default())
            .await
            .map(done),
        "toggle" => proxy.toggle().await.map(|mode| json!({ "mode": mode })),
        "get_status" => {
            let raw = proxy.get_status().await;
            raw.map(|raw| serde_json::from_str(&raw).unwrap_or(Value::String(raw)))
        }
        "session_start" => proxy.session_started().await.map(done),
        "session_end" => proxy.session_ended().await.map(done),
        "confirm_mirror" => proxy.confirm_mirror().await.map(done),
        "reload" => proxy.reload().await.map(done),
        "quit" => proxy.quit().await.map(done),
        other => {
            return Err(ApiError::new(
                ErrorCode::InvalidArguments,
                format!("`{other}` is not available over D-Bus"),
            ))
        }
    };
    reply.map_err(|err| {
        const GONE: [&str; 3] = [
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
        ];
        // Without the D-Bus error name, which means nothing to the user.
        let message = match &err {
            zbus::Error::MethodError(name, _, _) if GONE.contains(&name.as_str()) => {
                return ApiError::new(
                    ErrorCode::DaemonNotRunning,
                    format!("Perdeon daemon stopped before it answered `{method}`"),
                );
            }
            zbus::Error::MethodError(_, Some(detail), _) => detail.clone(),
            other => other.to_string(),
        };
        match method {
            "set_mode" | "toggle" => mode_error(message),
            "confirm_mirror" => ApiError::new(ErrorCode::InvalidArguments, message),
            "reload" => ApiError::new(ErrorCode::ConfigValidationError, message),
            _ => ApiError::new(ErrorCode::InternalError, message),
        }
    })
}
