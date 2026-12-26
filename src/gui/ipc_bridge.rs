//! Direct IPC & ControlService bridge for the Settings GUI (zero CLI subprocess spawning).

use std::path::Path;
use std::sync::OnceLock;

use serde_json::json;

use crate::config::{Config, Rollback};
use crate::core::capabilities::PlatformCapabilities;
use crate::core::control::{
    diff_configs, ConfigDiffEntry, ControlService, DiagnosticsReport, ErrorCode,
};
use crate::core::types::RequestedMode;
use crate::ipc::{default_ipc_endpoint, IpcClient};
use crate::modes::StatusReport;
use crate::platform::runtime_capabilities;

pub(super) fn shared_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RT: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    match RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("perdeon-gui-ipc")
            .enable_all()
            .build()
            .map_err(|e| format!("Tokio runtime error: {e}"))
    }) {
        Ok(rt) => Ok(rt),
        Err(msg) => Err(msg.clone()),
    }
}

fn run_async<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let rt = shared_runtime()?;
    rt.block_on(fut)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadOutcome {
    /// The new settings are in effect. The text says what kept the screens from following them.
    Reloaded(Option<String>),
    DaemonStopped,
    Failed(String),
}

pub fn fetch_status() -> Result<StatusReport, String> {
    let endpoint = default_ipc_endpoint();
    run_async(async move {
        let client = IpcClient::new(endpoint);
        let val = client
            .call("get_status", json!({}))
            .await
            .map_err(|e| e.message)?;
        serde_json::from_value(val).map_err(|e| format!("Invalid status payload: {e}"))
    })
}

pub fn send_mode(mode: RequestedMode) -> Result<(), String> {
    let endpoint = default_ipc_endpoint();
    run_async(async move {
        let client = IpcClient::new(endpoint);
        client
            .call("set_mode", json!({ "mode": mode.as_str() }))
            .await
            .map(|_| ())
            .map_err(|e| e.message)
    })
}

pub fn send_confirm_mirror() -> Result<(), String> {
    let endpoint = default_ipc_endpoint();
    run_async(async move {
        let client = IpcClient::new(endpoint);
        client
            .call("confirm_mirror", json!({}))
            .await
            .map(|_| ())
            .map_err(|e| e.message)
    })
}

pub fn send_reload_detailed() -> ReloadOutcome {
    let endpoint = default_ipc_endpoint();
    let Ok(rt) = shared_runtime() else {
        return ReloadOutcome::Failed("Tokio runtime unavailable".to_string());
    };
    rt.block_on(async move {
        let client = IpcClient::new(endpoint);
        match client.call("reload", json!({})).await {
            Ok(answer) => ReloadOutcome::Reloaded(answer["warning"].as_str().map(str::to_owned)),
            Err(err) if err.code == ErrorCode::DaemonNotRunning => ReloadOutcome::DaemonStopped,
            Err(err) => ReloadOutcome::Failed(err.message),
        }
    })
}

pub fn send_reload() -> Result<(), String> {
    match send_reload_detailed() {
        ReloadOutcome::Reloaded(_) => Ok(()),
        ReloadOutcome::DaemonStopped => Err("Perdeon daemon is not running".to_string()),
        ReloadOutcome::Failed(msg) => Err(msg),
    }
}

/// Returns once the daemon has gone, see [`IpcClient::quit`].
pub fn send_quit() -> Result<(), String> {
    let endpoint = default_ipc_endpoint();
    run_async(async move {
        let client = IpcClient::new(endpoint);
        client.quit().await.map_err(|e| e.message)
    })
}

pub fn fetch_capabilities() -> PlatformCapabilities {
    let endpoint = default_ipc_endpoint();
    let remote = run_async(async move {
        let client = IpcClient::new(endpoint);
        let val = client
            .call("get_capabilities", json!({}))
            .await
            .map_err(|e| e.message)?;
        serde_json::from_value(val).map_err(|e| e.to_string())
    });
    remote.unwrap_or_else(|_| runtime_capabilities())
}

pub fn fetch_diagnostics(config_path: &Path) -> DiagnosticsReport {
    let endpoint = default_ipc_endpoint();
    let svc = ControlService::new(config_path.to_path_buf());
    let daemon_running = fetch_status().is_ok();
    let caps = fetch_capabilities();
    svc.diagnose(caps, endpoint, daemon_running)
}

pub fn rollback_saved_config(config_path: &Path) -> Result<(Rollback, ReloadOutcome), String> {
    let rollback = Config::rollback(config_path).map_err(|e| e.to_string())?;
    Ok((rollback, send_reload_detailed()))
}

pub fn compute_pending_diff(saved: &Config, draft: &Config) -> Vec<ConfigDiffEntry> {
    diff_configs(saved, draft)
}
