//! Cross-platform local control IPC (`UnixListener` 0600 on Linux/macOS; Named Pipe on Windows).
//!
//! Shared identically by CLI, GUI, MCP server, and daemon. Uses newline-delimited versioned JSON
//! envelopes (`api_version = "1.0"`) plus streaming event subscriptions (`subscribe_events`).

use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, warn};

use crate::core::control::{ApiError, ErrorCode, CONTROL_API_VERSION};
use crate::core::types::{ControlMode, EffectiveMode, RequestedMode};
use crate::modes::UNSUPPORTED_PREFIX;

/// Commands sent from IPC / D-Bus / Tray frontends into the daemon event loop.
#[derive(Debug)]
pub enum DaemonCommand {
    SetMode {
        mode: RequestedMode,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Toggle {
        reply: oneshot::Sender<Result<String, String>>,
    },
    GetStatus {
        reply: oneshot::Sender<Result<String, String>>,
    },
    ListDisplays {
        reply: oneshot::Sender<Result<Value, String>>,
    },
    GetCapabilities {
        reply: oneshot::Sender<Result<Value, String>>,
    },
    SessionStarted {
        reply: oneshot::Sender<Result<(), String>>,
    },
    SessionEnded {
        reply: oneshot::Sender<Result<(), String>>,
    },
    ConfirmMirror {
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// `Err`: the config was refused and the previous one stays in effect. `Ok(Some(_))`: the new
    /// config is in effect, but the screens could not follow it.
    Reload {
        reply: oneshot::Sender<Result<Option<String>, String>>,
    },
    Quit,
}

/// Wire request message sent over local IPC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub api_version: String,
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// Wire response message returned by the IPC daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub api_version: String,
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

impl IpcResponse {
    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, error: ApiError) -> Self {
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            id,
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}

/// Live event broadcast to `subscribe_events` IPC subscribers (CLI `events`, GUI, agents).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcEvent {
    pub api_version: String,
    pub event: String,
    pub mode: EffectiveMode,
    pub control: ControlMode,
    pub timestamp_epoch_s: u64,
}

impl IpcEvent {
    pub fn mode_changed(mode: EffectiveMode, control: ControlMode) -> Self {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            event: "mode_changed".to_string(),
            mode,
            control,
            timestamp_epoch_s: ts,
        }
    }

    pub fn config_reloaded(mode: EffectiveMode, control: ControlMode) -> Self {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            event: "config_reloaded".to_string(),
            mode,
            control,
            timestamp_epoch_s: ts,
        }
    }

    pub fn display_changed(mode: EffectiveMode, control: ControlMode) -> Self {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            event: "display_changed".to_string(),
            mode,
            control,
            timestamp_epoch_s: ts,
        }
    }
}

fn endpoint_override() -> Option<String> {
    let custom = std::env::var_os("PERDEON_IPC_ENDPOINT")?
        .to_string_lossy()
        .into_owned();
    (!custom.trim().is_empty()).then_some(custom)
}

fn state_dir_override() -> Option<std::ffi::OsString> {
    std::env::var_os("PERDEON_STATE_DIR").filter(|v| !v.is_empty())
}

/// True when this process was given its own endpoint or state directory (tests, QA, a second
/// Perdeon). Such a process must stay invisible to the installed daemon: it never requests the
/// well-known D-Bus name and never reaches for whichever daemon owns it.
pub fn is_isolated_instance() -> bool {
    endpoint_override().is_some() || state_dir_override().is_some()
}

/// Platform-appropriate local-only IPC endpoint string.
pub fn default_ipc_endpoint() -> String {
    if let Some(custom) = endpoint_override() {
        return custom;
    }
    #[cfg(unix)]
    {
        default_unix_socket_path().display().to_string()
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let state_dir = state_dir_override();
        windows_pipe_name(&user, state_dir.as_deref().map(Path::new))
    }
}

/// Pipe name for `user`; a custom state directory gets its own pipe, as it gets its own lock.
#[cfg(any(windows, test))]
fn windows_pipe_name(user: &str, state_dir: Option<&Path>) -> String {
    let ascii: String = user
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let mut name = if !ascii.is_empty() && ascii.len() == user.len() {
        format!(r"\\.\pipe\perdeon-control-{ascii}")
    } else {
        // Preserve uniqueness for non-ASCII Windows usernames via a hash suffix.
        let prefix = if ascii.is_empty() { "u" } else { &ascii };
        let hash = fnv1a(user.as_bytes());
        format!(r"\\.\pipe\perdeon-control-{prefix}-{hash:016x}")
    };
    if let Some(dir) = state_dir {
        // Windows paths are case-insensitive, so one directory must give one name.
        let key = dir.to_string_lossy().to_lowercase();
        name.push_str(&format!("-state-{:016x}", fnv1a(key.as_bytes())));
    }
    name
}

#[cfg(any(windows, test))]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(unix)]
pub fn default_unix_socket_path() -> PathBuf {
    if let Some(dir) = state_dir_override() {
        return PathBuf::from(dir).join("perdeon.sock");
    }
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime).join("perdeon.sock");
    }
    crate::state::default_state_dir().join("perdeon.sock")
}

/// Refuses an endpoint that a live daemon already serves. The daemon calls this before it touches
/// the displays, and the server repeats it before binding.
pub async fn ensure_endpoint_is_free(endpoint: &str) -> Result<(), ApiError> {
    match connect_endpoint(endpoint).await {
        Err(err) if err.code == ErrorCode::DaemonNotRunning => Ok(()),
        Err(err) if err.code == ErrorCode::InvalidArguments => Err(err),
        // Connected, busy, or not ours: in every case something else is behind the endpoint.
        _ => Err(ApiError::new(
            ErrorCode::Conflict,
            format!("Another Perdeon daemon already uses {endpoint}"),
        )
        .with_hint("Stop it with `perdeon quit`, or give this one its own PERDEON_STATE_DIR")),
    }
}

/// Starts the local-only IPC server on Unix domain socket (`0600`) or Windows Named Pipe.
pub struct IpcServerHandle {
    pub endpoint: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
    #[cfg(unix)]
    socket_path: PathBuf,
    #[cfg(unix)]
    socket_id: Option<(u64, u64)>,
}

/// `(device, inode)` of the directory entry at `path`, without following symlinks.
#[cfg(unix)]
fn file_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

/// Removes `path` only while it is still the file identified by `id`: another daemon may have
/// bound its own socket there since.
#[cfg(unix)]
fn remove_socket_if_same(path: &Path, id: Option<(u64, u64)>) {
    if id.is_some() && file_id(path) == id {
        let _ = std::fs::remove_file(path);
    }
}

impl IpcServerHandle {
    pub fn shutdown(mut self) {
        // Before the listener closes: while it is open its inode number cannot be reused.
        #[cfg(unix)]
        remove_socket_if_same(&self.socket_path, self.socket_id);
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

#[cfg(unix)]
pub async fn start_ipc_server(
    endpoint: Option<String>,
    cmd_tx: mpsc::Sender<DaemonCommand>,
    event_tx: broadcast::Sender<IpcEvent>,
) -> Result<IpcServerHandle> {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    let socket_path = PathBuf::from(endpoint.unwrap_or_else(default_ipc_endpoint));
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("IPC dizini oluşturulamadı: {}", parent.display()))?;
    }
    // The InstanceLock does not cover this path: a daemon with another state directory holds another
    // lock. Only a socket that nobody answers is stale.
    if let Some(found) = file_id(&socket_path) {
        use std::os::unix::fs::FileTypeExt;
        let is_socket =
            std::fs::symlink_metadata(&socket_path).is_ok_and(|meta| meta.file_type().is_socket());
        if !is_socket {
            anyhow::bail!(
                "IPC endpoint {} is an existing file, not a socket",
                socket_path.display()
            );
        }
        ensure_endpoint_is_free(&socket_path.to_string_lossy()).await?;
        remove_socket_if_same(&socket_path, Some(found));
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("IPC soketi açılamadı: {}", socket_path.display()))?;
    let socket_id = file_id(&socket_path);
    // Strictly restrict socket access to the current OS user (0600).
    let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let endpoint_str = socket_path.display().to_string();
    let log_ep = endpoint_str.clone();

    tokio::spawn(async move {
        debug!(endpoint = %log_ep, "Yerel Unix IPC sunucusu dinliyor");
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _)) => {
                            let c_tx = cmd_tx.clone();
                            let e_rx = event_tx.subscribe();
                            tokio::spawn(async move {
                                let (reader, writer) = stream.into_split();
                                handle_ipc_connection(reader, writer, c_tx, e_rx).await;
                            });
                        }
                        Err(err) => {
                            warn!(error = %err, "IPC bağlantısı kabul edilemedi");
                        }
                    }
                }
            }
        }
    });

    Ok(IpcServerHandle {
        endpoint: endpoint_str,
        shutdown_tx: Some(shutdown_tx),
        socket_path,
        socket_id,
    })
}

#[cfg(windows)]
pub async fn start_ipc_server(
    endpoint: Option<String>,
    cmd_tx: mpsc::Sender<DaemonCommand>,
    event_tx: broadcast::Sender<IpcEvent>,
) -> Result<IpcServerHandle> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let pipe_name = endpoint.unwrap_or_else(default_ipc_endpoint);
    // `first_pipe_instance` refuses too, but only with an access error that explains nothing.
    ensure_endpoint_is_free(&pipe_name).await?;
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(&pipe_name)
        .with_context(|| format!("Windows Named Pipe oluşturulamadı: {pipe_name}"))?;

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
    let endpoint_str = pipe_name.clone();

    tokio::spawn(async move {
        debug!(endpoint = %pipe_name, "Windows yerel Named Pipe IPC sunucusu dinliyor");
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    break;
                }
                conn_res = server.connect() => {
                    if let Err(err) = conn_res {
                        warn!(error = %err, "Named Pipe istemci bağlantısı başarısız");
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                        continue;
                    }
                    let connected = server;
                    let mut created = None;
                    for _ in 0..5 {
                        match ServerOptions::new().reject_remote_clients(true).create(&pipe_name) {
                            Ok(next_server) => {
                                created = Some(next_server);
                                break;
                            }
                            Err(err) => {
                                warn!(error = %err, "Sonraki Named Pipe örneği oluşturulamadı; yeniden deneniyor");
                                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                            }
                        }
                    }
                    let Some(next_server) = created else {
                        break;
                    };
                    server = next_server;
                    let c_tx = cmd_tx.clone();
                    let e_rx = event_tx.subscribe();
                    tokio::spawn(async move {
                        let (reader, writer) = tokio::io::split(connected);
                        handle_ipc_connection(reader, writer, c_tx, e_rx).await;
                    });
                }
            }
        }
    });

    Ok(IpcServerHandle {
        endpoint: endpoint_str,
        shutdown_tx: Some(shutdown_tx),
    })
}

async fn handle_ipc_connection<R, W>(
    reader: R,
    mut writer: W,
    cmd_tx: mpsc::Sender<DaemonCommand>,
    mut event_rx: broadcast::Receiver<IpcEvent>,
) where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: IpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let resp = IpcResponse::err(
                    0,
                    ApiError::new(
                        ErrorCode::InvalidArguments,
                        format!("Invalid IPC JSON request: {err}"),
                    ),
                );
                let _ = write_json_line(&mut writer, &resp).await;
                continue;
            }
        };

        if req.method == "subscribe_events" {
            let ack = IpcResponse::ok(req.id, serde_json::json!({ "subscribed": true }));
            if write_json_line(&mut writer, &ack).await.is_err() {
                break;
            }
            loop {
                match event_rx.recv().await {
                    Ok(ev) => {
                        if write_json_line(&mut writer, &ev).await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        }

        if req.method == "quit" {
            // Answered first: the daemon may be gone before this task runs again.
            let ack = IpcResponse::ok(req.id, serde_json::json!({ "quitting": true }));
            let _ = write_json_line(&mut writer, &ack).await;
            let _ = cmd_tx.send(DaemonCommand::Quit).await;
            // Never closed here, only by the system when this process ends. That tells the client
            // that the layout is restored and the instance lock is free, see `IpcClient::quit`.
            std::mem::forget((lines, writer));
            return;
        }

        let resp = dispatch_ipc_request(&req, &cmd_tx).await;
        if write_json_line(&mut writer, &resp).await.is_err() {
            break;
        }
    }
}

/// Turns a daemon message about a failed mode change into a coded error.
pub(crate) fn mode_error(message: String) -> ApiError {
    match message.strip_prefix(UNSUPPORTED_PREFIX) {
        Some(reason) => ApiError::new(ErrorCode::UnsupportedCapability, reason),
        None => ApiError::new(ErrorCode::DisplayBackendError, message),
    }
}

/// [`mode_error`] for a failed change to mirror. Backends without native mirroring refuse with a
/// plain message; scripts need to tell that apart from a display system that failed.
async fn mirror_error(cmd_tx: &mpsc::Sender<DaemonCommand>, message: String) -> ApiError {
    let mut error = mode_error(message);
    let (tx, rx) = oneshot::channel();
    let _ = cmd_tx
        .send(DaemonCommand::GetCapabilities { reply: tx })
        .await;
    if let Ok(Ok(caps)) = rx.await {
        if caps["mirroring"]["state"] == "unsupported" {
            error.code = ErrorCode::UnsupportedCapability;
        }
    }
    error
}

async fn dispatch_ipc_request(
    req: &IpcRequest,
    cmd_tx: &mpsc::Sender<DaemonCommand>,
) -> IpcResponse {
    match req.method.as_str() {
        "get_status" => {
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::GetStatus { reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(raw)) => {
                    let val: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
                    IpcResponse::ok(req.id, val)
                }
                Ok(Err(e)) => IpcResponse::err(req.id, ApiError::new(ErrorCode::InternalError, e)),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "list_displays" => {
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::ListDisplays { reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(val)) => IpcResponse::ok(req.id, val),
                Ok(Err(e)) => {
                    IpcResponse::err(req.id, ApiError::new(ErrorCode::DisplayBackendError, e))
                }
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "get_capabilities" => {
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::GetCapabilities { reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(val)) => IpcResponse::ok(req.id, val),
                Ok(Err(e)) => IpcResponse::err(req.id, ApiError::new(ErrorCode::InternalError, e)),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "set_mode" => {
            let Some(mode_str) = req.params.get("mode").and_then(|v| v.as_str()) else {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InvalidArguments, "Missing string param `mode`"),
                );
            };
            let mode = match RequestedMode::parse(mode_str) {
                Ok(m) => m,
                Err(e) => {
                    return IpcResponse::err(req.id, ApiError::new(ErrorCode::InvalidArguments, e))
                }
            };
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::SetMode { mode, reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(())) => IpcResponse::ok(req.id, serde_json::json!({ "mode": mode.as_str() })),
                Ok(Err(e)) if mode == RequestedMode::Mirror => {
                    IpcResponse::err(req.id, mirror_error(cmd_tx, e).await)
                }
                Ok(Err(e)) => IpcResponse::err(req.id, mode_error(e)),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "toggle" => {
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::Toggle { reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(mode)) => IpcResponse::ok(req.id, serde_json::json!({ "mode": mode })),
                Ok(Err(e)) => IpcResponse::err(req.id, mirror_error(cmd_tx, e).await),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "session_start" => {
            let (tx, rx) = oneshot::channel();
            let _ = cmd_tx
                .send(DaemonCommand::SessionStarted { reply: tx })
                .await;
            match rx.await {
                Ok(Ok(())) => IpcResponse::ok(req.id, serde_json::json!({ "session": "started" })),
                Ok(Err(e)) => IpcResponse::err(req.id, ApiError::new(ErrorCode::InternalError, e)),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "session_end" => {
            let (tx, rx) = oneshot::channel();
            let _ = cmd_tx.send(DaemonCommand::SessionEnded { reply: tx }).await;
            match rx.await {
                Ok(Ok(())) => IpcResponse::ok(req.id, serde_json::json!({ "session": "ended" })),
                Ok(Err(e)) => IpcResponse::err(req.id, ApiError::new(ErrorCode::InternalError, e)),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "confirm_mirror" => {
            let (tx, rx) = oneshot::channel();
            if cmd_tx
                .send(DaemonCommand::ConfirmMirror { reply: tx })
                .await
                .is_err()
            {
                return IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::DaemonNotRunning, "Daemon command channel closed"),
                );
            }
            match rx.await {
                Ok(Ok(())) => IpcResponse::ok(
                    req.id,
                    serde_json::json!({ "confirmed": true, "mode": "mirror" }),
                ),
                // Nothing was waiting for approval: the request was wrong, not the display system.
                Ok(Err(e)) if e.starts_with("No pending") || e.starts_with("No active trigger") => {
                    IpcResponse::err(req.id, ApiError::new(ErrorCode::InvalidArguments, e))
                }
                Ok(Err(e)) => IpcResponse::err(req.id, mirror_error(cmd_tx, e).await),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        "reload" => {
            let (tx, rx) = oneshot::channel();
            let _ = cmd_tx.send(DaemonCommand::Reload { reply: tx }).await;
            match rx.await {
                Ok(Ok(warning)) => IpcResponse::ok(
                    req.id,
                    serde_json::json!({ "reloaded": true, "warning": warning }),
                ),
                Ok(Err(e)) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::ConfigValidationError, e).with_hint(
                        "The daemon keeps its previous settings. Correct the config and run `perdeon reload`, or undo the change with `perdeon config rollback`",
                    ),
                ),
                Err(_) => IpcResponse::err(
                    req.id,
                    ApiError::new(ErrorCode::InternalError, "Daemon dropped reply"),
                ),
            }
        }
        other => IpcResponse::err(
            req.id,
            ApiError::new(
                ErrorCode::InvalidArguments,
                format!("Unknown IPC method: \"{other}\""),
            ),
        ),
    }
}

async fn write_json_line<W, T>(writer: &mut W, payload: &T) -> Result<()>
where
    W: tokio::io::AsyncWrite + Unpin,
    T: Serialize,
{
    let mut line = serde_json::to_string(payload)?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

/// Longest wait for a pipe instance or an answer that needs no display change.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// Mode changes wait for the display server or a compositor tool, sometimes more than once.
const DISPLAY_CHANGE_LIMIT: Duration = Duration::from_secs(30);

/// Longest wait for the daemon to end after `quit`, including the answer. The service unit gives it
/// the same time (`TimeoutStopSec`).
pub(crate) const QUIT_LIMIT: Duration = Duration::from_secs(15);

fn is_display_change(method: &str) -> bool {
    matches!(
        method,
        "set_mode" | "toggle" | "confirm_mirror" | "session_start" | "session_end" | "reload"
    )
}

pub(crate) fn answer_limit(method: &str) -> Duration {
    if is_display_change(method) {
        DISPLAY_CHANGE_LIMIT
    } else {
        ANSWER_LIMIT
    }
}

/// Only an endpoint nobody listens on means "not running"; callers may then look for the daemon
/// elsewhere. Any other failure has to reach the user as it is.
fn connect_error(endpoint: &str, err: &std::io::Error) -> ApiError {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            let hint = if is_isolated_instance() {
                "Start it with `perdeon daemon` in the same environment"
            } else if cfg!(target_os = "linux") {
                "Start daemon with `perdeon daemon` or `systemctl --user start perdeon.service`"
            } else {
                "Start daemon with `perdeon daemon`"
            };
            ApiError::new(
                ErrorCode::DaemonNotRunning,
                format!("Perdeon daemon is not running ({endpoint}): {err}"),
            )
            .with_hint(hint)
        }
        ErrorKind::PermissionDenied => ApiError::new(
            ErrorCode::PermissionRequired,
            format!("Access to the Perdeon daemon was denied ({endpoint}): {err}"),
        )
        .with_hint("Run the command as the user who started the daemon"),
        ErrorKind::InvalidInput => ApiError::new(
            ErrorCode::InvalidArguments,
            format!("Unusable IPC endpoint ({endpoint}): {err}"),
        )
        .with_hint("Set PERDEON_IPC_ENDPOINT to a shorter path"),
        _ => ApiError::new(
            ErrorCode::InternalError,
            format!("Cannot reach the Perdeon daemon ({endpoint}): {err}"),
        ),
    }
}

fn not_responding(endpoint: &str, method: &str, limit: Duration, pid: Option<i32>) -> ApiError {
    let end_process = match pid {
        Some(pid) => format!("end process {pid} (`kill -KILL {pid}`)"),
        None if cfg!(windows) => "end the `perdeon daemon` process in Task Manager".to_string(),
        None => "end the `perdeon daemon` process".to_string(),
    };
    let restart = if cfg!(target_os = "linux") && !is_isolated_instance() {
        "run `systemctl --user restart perdeon.service`, or "
    } else {
        ""
    };
    let mut hint = format!(
        "To recover, {restart}{end_process} and start `perdeon daemon` again; it recovers the display layout."
    );
    if is_display_change(method) || method == "quit" {
        hint.push_str(
            " The command may still take effect: check `perdeon status` before repeating it.",
        );
    }
    ApiError::new(
        ErrorCode::InternalError,
        format!(
            "Perdeon daemon is not responding ({endpoint}): no answer to `{method}` within {} s",
            limit.as_secs()
        ),
    )
    .with_hint(hint)
}

/// The daemon took the `quit` but its process is still there.
pub(crate) fn still_stopping(endpoint: &str, limit: Duration) -> ApiError {
    ApiError::new(
        ErrorCode::InternalError,
        format!(
            "Perdeon daemon is still shutting down ({endpoint}): it has not ended within {} s",
            limit.as_secs()
        ),
    )
    .with_hint(
        "It may still be restoring the display layout. Wait until the `perdeon daemon` process has ended before you start or remove Perdeon.",
    )
}

#[cfg(unix)]
type EndpointStream = tokio::net::UnixStream;
#[cfg(windows)]
type EndpointStream = tokio::net::windows::named_pipe::NamedPipeClient;

#[cfg(unix)]
async fn connect_endpoint(endpoint: &str) -> Result<EndpointStream, ApiError> {
    EndpointStream::connect(endpoint)
        .await
        .map_err(|e| connect_error(endpoint, &e))
}

#[cfg(windows)]
async fn connect_endpoint(endpoint: &str) -> Result<EndpointStream, ApiError> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_PIPE_BUSY: i32 = 231;
    let deadline = tokio::time::Instant::now() + ANSWER_LIMIT;
    loop {
        match ClientOptions::new().open(endpoint) {
            Ok(stream) => return Ok(stream),
            // All instances are taken, so a daemon exists: this must not read as "not running".
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(not_responding(endpoint, "connect", ANSWER_LIMIT, None));
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(e) => return Err(connect_error(endpoint, &e)),
        }
    }
}

/// Process behind the endpoint, for the recovery hint. The kernel knows it even if the daemon never
/// accepts the connection.
fn server_pid(stream: &EndpointStream) -> Option<i32> {
    #[cfg(unix)]
    {
        stream.peer_cred().ok().and_then(|cred| cred.pid())
    }
    #[cfg(windows)]
    {
        let _ = stream;
        None
    }
}

fn transport_error(err: impl std::fmt::Display) -> ApiError {
    ApiError::new(
        ErrorCode::InternalError,
        format!("Lost the connection to the Perdeon daemon: {err}"),
    )
}

/// Writes one request and reads the line that answers it.
async fn exchange<R, W>(
    lines: &mut tokio::io::Lines<R>,
    writer: &mut W,
    req: &IpcRequest,
) -> Result<IpcResponse, ApiError>
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    write_json_line(writer, req)
        .await
        .map_err(transport_error)?;
    let line = lines
        .next_line()
        .await
        .map_err(transport_error)?
        .ok_or_else(|| transport_error(format!("it closed without answering `{}`", req.method)))?;
    serde_json::from_str(line.trim()).map_err(|e| {
        ApiError::new(
            ErrorCode::InternalError,
            format!("Invalid IPC response: {e}"),
        )
    })
}

/// Cross-platform local IPC client used by CLI, GUI, and MCP server.
#[derive(Debug, Clone)]
pub struct IpcClient {
    endpoint: String,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new(default_ipc_endpoint())
    }
}

impl IpcClient {
    pub fn new(endpoint: String) -> Self {
        Self { endpoint }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Probes whether the local daemon IPC endpoint is reachable.
    pub async fn is_reachable(&self) -> bool {
        self.call("get_status", serde_json::json!({})).await.is_ok()
    }

    /// Sends one request and awaits its structured response.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let (result, _) = self.request(method, params).await?;
        Ok(result)
    }

    /// Asks the daemon to quit and returns once it has gone: the display layout is restored and
    /// another daemon can start.
    pub async fn quit(&self) -> Result<(), ApiError> {
        self.quit_within(QUIT_LIMIT).await
    }

    async fn quit_within(&self, limit: Duration) -> Result<(), ApiError> {
        let deadline = tokio::time::Instant::now() + limit;
        let (_, mut connection) = self.request("quit", Value::Null).await?;
        // The connection ends with the daemon's process. How it ends does not matter.
        let mut rest = Vec::new();
        tokio::time::timeout_at(deadline, connection.read_to_end(&mut rest))
            .await
            .map(|_| ())
            .map_err(|_| still_stopping(&self.endpoint, limit))
    }

    /// Sends one request within its time limit. Also returns the open connection, for streaming.
    async fn request(
        &self,
        method: &str,
        params: Value,
    ) -> Result<(Value, impl tokio::io::AsyncBufRead + Unpin), ApiError> {
        let req = IpcRequest {
            api_version: CONTROL_API_VERSION.to_string(),
            id: 1,
            method: method.to_string(),
            params,
        };
        let stream = connect_endpoint(&self.endpoint).await?;
        let pid = server_pid(&stream);
        let (reader, mut writer) = tokio::io::split(stream);
        let mut lines = BufReader::new(reader).lines();
        let limit = answer_limit(method);
        let resp = tokio::time::timeout(limit, exchange(&mut lines, &mut writer, &req))
            .await
            .unwrap_or_else(|_| Err(not_responding(&self.endpoint, method, limit, pid)))?;
        if resp.ok {
            Ok((resp.result.unwrap_or(Value::Null), lines.into_inner()))
        } else {
            Err(resp.error.unwrap_or_else(|| {
                ApiError::new(ErrorCode::InternalError, "Daemon returned unknown error")
            }))
        }
    }

    /// Streams live [`IpcEvent`]s from the daemon until the callback returns `false` or stream ends.
    pub async fn subscribe_events<F>(&self, mut on_event: F) -> Result<(), ApiError>
    where
        F: FnMut(IpcEvent) -> bool,
    {
        let (_, stream) = self.request("subscribe_events", Value::Null).await?;
        let mut lines = stream.lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(ev) = serde_json::from_str::<IpcEvent>(line.trim()) {
                if !on_event(ev) {
                    break;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pipe_name_is_stable_per_user_and_separate_per_state_dir() {
        let installed = windows_pipe_name("tester", None);
        assert_eq!(installed, r"\\.\pipe\perdeon-control-tester");

        let isolated = windows_pipe_name("tester", Some(Path::new(r"C:\Temp\A")));
        assert_ne!(isolated, installed);
        assert_eq!(
            isolated,
            windows_pipe_name("tester", Some(Path::new(r"c:\temp\a")))
        );
        assert_ne!(
            isolated,
            windows_pipe_name("tester", Some(Path::new(r"C:\Temp\B")))
        );
        assert_ne!(
            windows_pipe_name("Çağrı", None),
            windows_pipe_name("Çağla", None)
        );
    }

    /// The server lives in this process, which does not end, so the client must not report success.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_daemon_that_is_still_there_after_quit_is_not_reported_as_stopped() {
        let dir = tempfile::TempDir::new().unwrap();
        let endpoint = dir.path().join("quit.sock").display().to_string();
        let (cmd_tx, mut cmd_rx) = mpsc::channel(4);
        let (event_tx, _) = broadcast::channel(4);
        let server = start_ipc_server(Some(endpoint.clone()), cmd_tx, event_tx)
            .await
            .unwrap();
        let client = IpcClient::new(endpoint);
        let err = client
            .quit_within(Duration::from_millis(300))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::InternalError);
        assert!(err.message.contains("still shutting down"), "{err}");
        assert!(matches!(cmd_rx.try_recv(), Ok(DaemonCommand::Quit)));
        server.shutdown();
        let gone = client.quit().await.unwrap_err();
        assert_eq!(gone.code, ErrorCode::DaemonNotRunning);
    }

    #[test]
    fn mode_errors_separate_missing_features_from_failures() {
        let missing = mode_error("UNSUPPORTED_CAPABILITY: no layer shell".into());
        assert_eq!(missing.code, ErrorCode::UnsupportedCapability);
        assert_eq!(missing.message, "no layer shell");
        assert_eq!(
            mode_error("CRTC busy".into()).code,
            ErrorCode::DisplayBackendError
        );
    }
}
