//! Optional, local-only Model Context Protocol (MCP) server over `stdio`.
//!
//! Security & architecture guarantees:
//! - Transport: `stdin`/`stdout` JSON-RPC 2.0 only (never opens a network listener).
//! - Shared API: every operation executes through `ControlService` and `IpcClient`, identical to
//!   CLI and GUI.
//! - Least privilege: exposes ONLY typed Perdeon display/curtain/automation operations. Provides
//!   NO arbitrary shell execution and NO general filesystem read/write tools.
//! - Privacy respected: agents cannot bypass `AutomationPolicy` or `ProtectionMode` silently;
//!   all config mutations support `dry_run`, field-level diffing, atomic backup, and `rollback`.

use std::path::PathBuf;

use anyhow::Result;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::config::{
    AutomationPolicy, FitMode, LogoPosition, PointerPolicy, PosterOutputsSpec, ProfileOverride,
    ProtectionMode, WindowMode,
};
use crate::core::control::{config_json_schema, ApiError, ConfigPatch, ControlService, ErrorCode};
use crate::core::types::RequestedMode;
use crate::ipc::{default_ipc_endpoint, IpcClient};
use crate::platform::{query_monitors_platform, runtime_capabilities};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const MCP_LATEST_PROTOCOL_VERSION: &str = "2025-06-18";
pub const MCP_SUPPORTED_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];

/// Shared runtime context for MCP request dispatch.
#[derive(Debug, Clone)]
pub struct McpContext {
    pub config_path: PathBuf,
    pub ipc_endpoint: String,
}

/// Stateful per-connection MCP session tracking negotiated `protocolVersion`.
#[derive(Debug, Clone)]
pub struct McpSession {
    pub ctx: McpContext,
    pub protocol_version: String,
}

impl McpSession {
    pub fn new(ctx: McpContext) -> Self {
        Self {
            ctx,
            protocol_version: MCP_LATEST_PROTOCOL_VERSION.to_string(),
        }
    }

    pub fn supports_structured_content(&self) -> bool {
        self.protocol_version.as_str() >= "2025-06-18"
    }
}

impl McpContext {
    pub fn new(config_path: PathBuf, ipc_endpoint: Option<String>) -> Self {
        Self {
            config_path,
            ipc_endpoint: ipc_endpoint.unwrap_or_else(default_ipc_endpoint),
        }
    }

    fn control(&self) -> ControlService {
        ControlService::new(self.config_path.clone())
    }

    fn ipc(&self) -> IpcClient {
        IpcClient::new(self.ipc_endpoint.clone())
    }
}

/// Runs the local MCP stdio loop until EOF on stdin.
pub async fn run_stdio_server(ctx: McpContext) -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();
    let mut session = McpSession::new(ctx);

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                });
                write_mcp_line(&mut stdout, &resp).await?;
                continue;
            }
        };

        if let Some(reply) = handle_mcp_request_with_session(parsed, &mut session).await {
            write_mcp_line(&mut stdout, &reply).await?;
        }
    }
    Ok(())
}

async fn write_mcp_line(stdout: &mut tokio::io::Stdout, payload: &Value) -> Result<()> {
    let mut out = serde_json::to_string(payload)?;
    out.push('\n');
    stdout.write_all(out.as_bytes()).await?;
    stdout.flush().await?;
    Ok(())
}

/// Stateless helper wrapper for unit tests (uses latest negotiated protocol version).
pub async fn handle_mcp_request(req: Value, ctx: &McpContext) -> Option<Value> {
    let mut session = McpSession::new(ctx.clone());
    handle_mcp_request_with_session(req, &mut session).await
}

/// Strict JSON-RPC 2.0 + MCP message handler with protocol version negotiation.
pub async fn handle_mcp_request_with_session(
    req: Value,
    session: &mut McpSession,
) -> Option<Value> {
    let Some(obj) = req.as_object() else {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32600, "message": "Invalid Request: expected JSON object (batch arrays unsupported)" }
        }));
    };

    let id = obj.get("id").cloned();
    if obj.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": { "code": -32600, "message": "Invalid Request: `jsonrpc` must equal \"2.0\"" }
        }));
    }

    let Some(method) = obj
        .get("method")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
    else {
        return Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": { "code": -32600, "message": "Invalid Request: missing non-empty string `method`" }
        }));
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    // Notifications (no `id`) must not emit a response per JSON-RPC 2.0.
    if method.starts_with("notifications/") || id.is_none() {
        return None;
    }
    let id = id.unwrap_or(Value::Null);
    let ctx = &session.ctx;

    match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(MCP_PROTOCOL_VERSION);
            let negotiated = if MCP_SUPPORTED_VERSIONS.contains(&requested) {
                requested
            } else {
                MCP_LATEST_PROTOCOL_VERSION
            };
            session.protocol_version = negotiated.to_string();
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "perdeon",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "Perdeon — Your displays, your rules. Use preview_config_changes or dry_run=true before applying config changes, and get_capabilities to inspect what the host OS supports."
                }
            }))
        }

        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),

        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        })),

        "tools/call" => {
            let Some(tool_name) = params
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|n| !n.is_empty())
            else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "Invalid params: missing string `name`" }
                }));
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v) if v.is_object() => v.clone(),
                Some(_) => {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": "Invalid params: `arguments` must be an object" }
                    }));
                }
            };
            if !is_known_tool(tool_name) {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": format!("Unknown MCP tool: \"{tool_name}\"") }
                }));
            }
            let tool_result = dispatch_tool(tool_name, args, ctx).await;
            let include_structured = session.supports_structured_content();
            Some(match tool_result {
                Ok(data) => {
                    let text = serde_json::to_string_pretty(&data).unwrap_or_default();
                    let mut result_obj = json!({
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    });
                    if include_structured {
                        result_obj["structuredContent"] = data;
                    }
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": result_obj
                    })
                }
                Err(api_err) => {
                    let err_json = serde_json::to_value(&api_err).unwrap_or(Value::Null);
                    let text = serde_json::to_string_pretty(&err_json).unwrap_or_default();
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": true
                        }
                    })
                }
            })
        }

        "resources/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "resources": [
                    {
                        "uri": "perdeon://status",
                        "name": "Perdeon Live Status",
                        "description": "Current daemon mode, active triggers, poster windows, and pointer confinement state",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "perdeon://capabilities",
                        "name": "Perdeon Platform Capabilities",
                        "description": "Runtime OS and display-server capabilities and permission statuses",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "perdeon://config/schema",
                        "name": "Perdeon Config JSON Schema",
                        "description": "JSON Schema (Draft 2020-12) for Perdeon's versioned config.toml",
                        "mimeType": "application/schema+json"
                    }
                ]
            }
        })),

        "resources/templates/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resourceTemplates": [] }
        })),

        "resources/read" => {
            let Some(uri) = params
                .get("uri")
                .and_then(|v| v.as_str())
                .filter(|u| !u.is_empty())
            else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "Invalid params: missing string `uri`" }
                }));
            };
            let (mime, content) = match uri {
                "perdeon://status" => (
                    "application/json",
                    ctx.ipc().call("get_status", json!({})).await,
                ),
                "perdeon://capabilities" => {
                    ("application/json", live_capabilities(&ctx.ipc()).await)
                }
                "perdeon://config/schema" => ("application/schema+json", Ok(config_json_schema())),
                other => (
                    "application/json",
                    Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("Unknown resource URI: \"{other}\""),
                    )),
                ),
            };
            Some(match content {
                Ok(val) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "contents": [{
                            "uri": uri,
                            "mimeType": mime,
                            "text": serde_json::to_string_pretty(&val).unwrap_or_default()
                        }]
                    }
                }),
                Err(e) => {
                    let rpc_code = match e.code {
                        ErrorCode::NotFound => -32002,
                        ErrorCode::InvalidArguments => -32602,
                        _ => -32603,
                    };
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": rpc_code, "message": e.message }
                    })
                }
            })
        }

        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {other}") }
        })),
    }
}

/// Lets a running daemon take over the config. Returns `daemon_reloaded`, `reload_error` and
/// `reload_warning`.
async fn maybe_reload_daemon(
    ctx: &McpContext,
    should_reload: bool,
) -> (bool, Option<String>, Option<String>) {
    if !should_reload {
        return (false, None, None);
    }
    match ctx.ipc().call("reload", json!({})).await {
        Ok(answer) => (true, None, answer["warning"].as_str().map(str::to_owned)),
        Err(err) if err.code == ErrorCode::DaemonNotRunning => (false, None, None),
        Err(err) => (false, Some(err.message), None),
    }
}

fn is_known_tool(name: &str) -> bool {
    matches!(
        name,
        "get_status"
            | "list_displays"
            | "get_capabilities"
            | "get_config"
            | "get_config_schema"
            | "validate_config"
            | "preview_config_changes"
            | "apply_config"
            | "set_mode"
            | "toggle"
            | "reload"
            | "confirm_mirror"
            | "session_start"
            | "session_end"
            | "set_poster"
            | "set_pointer_policy"
            | "set_automation_policy"
            | "list_triggers"
            | "add_trigger"
            | "remove_trigger"
            | "list_profiles"
            | "set_profile"
            | "remove_profile"
            | "apply_profile"
            | "rollback"
            | "diagnose"
    )
}

/// Capabilities of the running daemon, or of this process if none is reachable. MCP clients often start
/// the server without the session variables, and then only the daemon knows the real display server.
async fn live_capabilities(ipc: &IpcClient) -> Result<Value, ApiError> {
    if let Ok(val) = ipc.call("get_capabilities", json!({})).await {
        return Ok(val);
    }
    serde_json::to_value(runtime_capabilities())
        .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
}

/// Rejects arguments that the tool's advertised `inputSchema` does not allow, before the tool looks at
/// them: a mistyped or misspelled `dry_run` must never count as `false` and write the config.
/// Allowed values (enums, ranges) are checked where each value is parsed.
fn check_arguments(tool: &str, args: &Value) -> Result<(), ApiError> {
    let invalid = |message: String| ApiError::new(ErrorCode::InvalidArguments, message);
    let tools = tool_definitions();
    let schema = tools
        .iter()
        .find(|def| def["name"] == tool)
        .map(|def| &def["inputSchema"])
        .ok_or_else(|| {
            ApiError::new(ErrorCode::NotFound, format!("Unknown MCP tool: \"{tool}\""))
        })?;

    for key in schema["required"].as_array().into_iter().flatten() {
        let key = key.as_str().unwrap_or_default();
        if args.get(key).is_none() {
            return Err(invalid(format!("Missing `{key}` argument for {tool}")));
        }
    }
    for (key, value) in args.as_object().into_iter().flatten() {
        let Some(property) = schema["properties"].get(key) else {
            return Err(invalid(format!("Unknown argument `{key}` for {tool}")));
        };
        let (matches, expected) = match property["type"].as_str() {
            Some("boolean") => (value.is_boolean(), "a boolean (true or false)"),
            Some("integer") => (value.is_u64(), "a non-negative integer"),
            Some("string") => (value.is_string(), "a string"),
            Some("object") => (value.is_object(), "an object"),
            // Everything else (`poster_outputs`) has its own parser.
            _ => (true, ""),
        };
        if !matches {
            return Err(invalid(format!("`{key}` must be {expected}, got {value}")));
        }
    }
    Ok(())
}

async fn dispatch_tool(name: &str, args: Value, ctx: &McpContext) -> Result<Value, ApiError> {
    check_arguments(name, &args)?;
    let svc = ctx.control();
    let ipc = ctx.ipc();

    match name {
        "get_status" => ipc.call("get_status", json!({})).await,

        "list_displays" => {
            if let Ok(val) = ipc.call("list_displays", json!({})).await {
                return Ok(val);
            }
            let topo = query_monitors_platform()
                .map_err(|e| ApiError::new(ErrorCode::DisplayBackendError, e.to_string()))?;
            serde_json::to_value(topo)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
        }

        "get_capabilities" => live_capabilities(&ipc).await,

        "get_config" => {
            let cfg = svc.get_config()?;
            serde_json::to_value(cfg)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
        }

        "get_config_schema" => Ok(config_json_schema()),

        "validate_config" => {
            let check_files = args
                .get("check_files")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let cfg = svc.validate_config(check_files)?;
            Ok(json!({
                "valid": true,
                "config_path": svc.config_path().display().to_string(),
                "schema_version": cfg.schema_version,
                "checked_files": check_files
            }))
        }

        "preview_config_changes" => {
            let patch = ConfigPatch::from_json_value(&args["patch"])?;
            let report = svc.preview_patch(&patch)?;
            serde_json::to_value(report)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
        }

        "apply_config" => {
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let require_files = args
                .get("require_existing_files")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let patch_val = args.get("patch").cloned().ok_or_else(|| {
                ApiError::new(ErrorCode::InvalidArguments, "Missing `patch` object")
            })?;
            let patch = ConfigPatch::from_json_value(&patch_val)?;
            let report = svc.apply_patch(&patch, dry_run, require_files)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "set_mode" => {
            let mode_str = args.get("mode").and_then(|v| v.as_str()).ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidArguments,
                    "Missing `mode` (auto|poster|mirror)",
                )
            })?;
            let parsed = RequestedMode::parse(mode_str)
                .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e))?;
            ipc.call("set_mode", json!({ "mode": parsed.as_str() }))
                .await
        }

        "toggle" => ipc.call("toggle", json!({})).await,

        "reload" => ipc.call("reload", json!({})).await,

        "confirm_mirror" => ipc.call("confirm_mirror", json!({})).await,

        "session_start" => ipc.call("session_start", json!({})).await,

        "session_end" => ipc.call("session_end", json!({})).await,

        "set_poster" => {
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let mut patch = ConfigPatch::default();

            if let Some(outputs) = args.get("poster_outputs") {
                patch.poster_outputs = Some(
                    serde_json::from_value::<PosterOutputsSpec>(outputs.clone()).map_err(|e| {
                        ApiError::new(
                            ErrorCode::InvalidArguments,
                            format!("Invalid poster_outputs: {e}"),
                        )
                    })?,
                );
            }
            if let Some(bg) = args.get("background").and_then(|v| v.as_str()) {
                patch.background = Some(bg.to_string());
            }
            if let Some(speed) = args.get("video_speed") {
                patch.video_speed = Some(serde_json::from_value(speed.clone()).map_err(|e| {
                    ApiError::new(
                        ErrorCode::InvalidArguments,
                        format!("Invalid video_speed: {e}"),
                    )
                })?);
            }
            patch.video_muted = args.get("video_muted").and_then(Value::as_bool);
            patch.video_paused = args.get("video_paused").and_then(Value::as_bool);
            patch.video_loop = args.get("video_loop").and_then(Value::as_bool);
            if args.get("clear_logo").and_then(|v| v.as_bool()) == Some(true) {
                patch.logo = Some(None);
            } else if let Some(logo) = args.get("logo").and_then(|v| v.as_str()) {
                patch.logo = Some(Some(logo.to_string()));
            }
            if let Some(lw) = args.get("logo_width").and_then(|v| v.as_str()) {
                patch.logo_width = Some(lw.to_string());
            }
            if let Some(pos) = args.get("logo_position") {
                patch.logo_position = Some(
                    serde_json::from_value::<LogoPosition>(pos.clone()).map_err(|e| {
                        ApiError::new(
                            ErrorCode::InvalidArguments,
                            format!("Invalid logo_position: {e}"),
                        )
                    })?,
                );
            }
            if let Some(fit) = args.get("fit") {
                patch.fit = Some(serde_json::from_value::<FitMode>(fit.clone()).map_err(|e| {
                    ApiError::new(ErrorCode::InvalidArguments, format!("Invalid fit: {e}"))
                })?);
            }
            if let Some(hex) = args.get("background_color").and_then(|v| v.as_str()) {
                patch.background_color = Some(hex.to_string());
            }
            if let Some(pm) = args.get("protection_mode") {
                patch.protection_mode = Some(
                    serde_json::from_value::<ProtectionMode>(pm.clone()).map_err(|e| {
                        ApiError::new(
                            ErrorCode::InvalidArguments,
                            format!("Invalid protection_mode: {e}"),
                        )
                    })?,
                );
            }
            if let Some(evac) = args.get("evacuate_windows").and_then(|v| v.as_bool()) {
                patch.evacuate_windows = Some(Some(evac));
            }
            if let Some(wm) = args.get("window_mode") {
                patch.window_mode = Some(
                    serde_json::from_value::<WindowMode>(wm.clone()).map_err(|e| {
                        ApiError::new(
                            ErrorCode::InvalidArguments,
                            format!("Invalid window_mode: {e}"),
                        )
                    })?,
                );
            }

            let report = svc.apply_patch(&patch, dry_run, false)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "set_pointer_policy" => {
            let policy_str = args.get("policy").and_then(|v| v.as_str()).ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidArguments,
                    "Missing `policy` (block_poster_outputs|primary_only|disabled)",
                )
            })?;
            let policy = PointerPolicy::parse(policy_str)
                .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e))?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let patch = ConfigPatch {
                pointer_policy: Some(policy),
                ..Default::default()
            };
            let report = svc.apply_patch(&patch, dry_run, false)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "set_automation_policy" => {
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let policy = match args.get("policy") {
                Some(v) => Some(
                    serde_json::from_value::<AutomationPolicy>(v.clone()).map_err(|e| {
                        ApiError::new(
                            ErrorCode::InvalidArguments,
                            format!("Invalid automation policy: {e}"),
                        )
                    })?,
                ),
                None => None,
            };
            let patch = ConfigPatch {
                automation_policy: policy,
                grace_ms: args.get("grace_ms").and_then(|v| v.as_u64()),
                triggers_poll_ms: args.get("poll_ms").and_then(|v| v.as_u64()),
                session_timeout_min: args.get("session_timeout_min").and_then(|v| v.as_u64()),
                match_current_user_only: args
                    .get("match_current_user_only")
                    .and_then(|v| v.as_bool()),
                ..Default::default()
            };
            let report = svc.apply_patch(&patch, dry_run, false)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "list_triggers" => {
            let cfg = svc.get_config()?;
            Ok(json!({
                "processes": cfg.triggers.processes,
                "policy": cfg.triggers.policy,
                "match_current_user_only": cfg.triggers.match_current_user_only,
                "poll_ms": cfg.triggers.poll_ms,
                "grace_ms": cfg.mirror.grace_ms,
                "session_timeout_min": cfg.triggers.session_timeout_min,
                "rules": cfg.triggers.rules
            }))
        }

        "add_trigger" => {
            let proc_name = args
                .get("process")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::InvalidArguments, "Missing `process` name")
                })?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);

            let grace_ms = args.get("grace_ms").and_then(|v| v.as_u64());
            let report = svc.add_process_trigger_with_grace(proc_name, grace_ms, dry_run)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "remove_trigger" => {
            let proc_name = args
                .get("process")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::InvalidArguments, "Missing `process` name")
                })?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let report = svc.remove_process_trigger(proc_name, dry_run)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "list_profiles" => {
            let profiles = svc.list_profiles()?;
            serde_json::to_value(profiles)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
        }

        "set_profile" => {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArguments, "Missing `name`"))?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let fit = match args.get("fit") {
                Some(v) => Some(
                    serde_json::from_value::<FitMode>(v.clone())
                        .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e.to_string()))?,
                ),
                None => None,
            };
            let protection_mode = match args.get("protection_mode") {
                Some(v) => Some(
                    serde_json::from_value::<ProtectionMode>(v.clone())
                        .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e.to_string()))?,
                ),
                None => None,
            };
            let pointer_policy = match args.get("pointer_policy").and_then(|v| v.as_str()) {
                Some(s) => Some(
                    PointerPolicy::parse(s)
                        .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e))?,
                ),
                None => None,
            };
            let profile = ProfileOverride {
                description: args
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string),
                background: args
                    .get("background")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string),
                logo: args
                    .get("logo")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string),
                clear_logo: args.get("clear_logo").and_then(|v| v.as_bool()),
                fit,
                protection_mode,
                pointer_policy,
                ..Default::default()
            };
            let cfg = svc.upsert_profile(name, profile, dry_run)?;
            Ok(json!({
                "dry_run": dry_run,
                "profile": name,
                "profiles": cfg.profiles
            }))
        }

        "remove_profile" => {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArguments, "Missing `name`"))?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let cfg = svc.remove_profile(name, dry_run)?;
            Ok(json!({
                "dry_run": dry_run,
                "removed": name,
                "profiles": cfg.profiles
            }))
        }

        "apply_profile" => {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArguments, "Missing `name`"))?;
            let dry_run = args
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let report = svc.apply_profile(name, dry_run)?;
            let (daemon_reloaded, reload_error, reload_warning) = if !dry_run {
                maybe_reload_daemon(ctx, reload).await
            } else {
                (false, None, None)
            };
            Ok(json!({
                "dry_run": dry_run,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "report": report
            }))
        }

        "rollback" => {
            let reload = args.get("reload").and_then(|v| v.as_bool()).unwrap_or(true);
            let rollback = svc.rollback_config()?;
            let (daemon_reloaded, reload_error, reload_warning) =
                maybe_reload_daemon(ctx, reload).await;
            Ok(json!({
                "rolled_back": rollback.changed,
                "replaced_config_path": rollback.kept,
                "daemon_reloaded": daemon_reloaded,
                "reload_error": reload_error,
                "reload_warning": reload_warning,
                "config": rollback.config
            }))
        }

        "diagnose" => {
            let reachable = ipc.is_reachable().await;
            let caps = serde_json::from_value(live_capabilities(&ipc).await?)
                .unwrap_or_else(|_| runtime_capabilities());
            let diag = svc.diagnose(caps, ctx.ipc_endpoint.clone(), reachable);
            serde_json::to_value(diag)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))
        }

        other => Err(ApiError::new(
            ErrorCode::NotFound,
            format!("Unknown MCP tool: \"{other}\""),
        )),
    }
}

fn poster_outputs_schema() -> Value {
    json!({
        "description": "\"auto\" (all secondary displays) or a list of output names like [\"HDMI-2\"]",
        "anyOf": [
            { "type": "string", "enum": ["auto"] },
            { "type": "array", "minItems": 1, "items": { "type": "string", "minLength": 1 } }
        ]
    })
}

/// Schema of a [`ConfigPatch`]: the flat keys, and the same fields inside their TOML sections.
fn config_patch_schema() -> Value {
    let poll_ms = json!({ "type": "integer", "minimum": 50 });
    let general = json!({
        "primary": { "type": "string", "minLength": 1 },
        "poster_outputs": poster_outputs_schema(),
        "pointer_policy": { "type": "string", "enum": ["block_poster_outputs", "primary_only", "disabled"] },
        "pointer_guard": { "type": "string", "enum": ["auto", "standard", "strict"], "description": "macOS only. standard needs no permission; strict needs Accessibility; auto is strict only if that permission is already there." },
        "pointer_jail": { "type": "boolean", "description": "Turns confinement off, or on again with the policy it had. Use pointer_policy to choose one." },
        "poster_on_sleep": { "type": "boolean" },
        "listen_randr": { "type": "boolean" },
        "poll_ms": poll_ms
    });
    let poster = json!({
        "background": { "type": "string" },
        "video_speed": { "type": "integer", "minimum": 25, "maximum": 200 },
        "video_muted": { "type": "boolean" },
        "video_paused": { "type": "boolean" },
        "video_loop": { "type": "boolean" },
        "logo": { "type": ["string", "null"], "description": "null removes the logo" },
        "logo_width": { "type": "string", "description": "e.g. \"24%\" or \"640px\"" },
        "logo_position": { "type": "string", "enum": ["center", "top-left", "top-center", "top-right", "center-left", "center-right", "bottom-left", "bottom-center", "bottom-right"] },
        "fit": { "type": "string", "enum": ["zoom", "fit", "stretch", "center"] },
        "background_color": { "type": "string", "description": "Hex color like #101014" },
        "window_mode": { "type": "string", "enum": ["ewmh-below", "strict-above", "desktop", "override"] },
        "protection_mode": { "type": "string", "enum": ["standard", "strict"] },
        "evacuate_windows": { "type": ["boolean", "null"], "description": "null follows protection_mode" }
    });
    let mirror = json!({
        "restore_mode": { "type": "string", "description": "\"snapshot\", \"max\" or \"<W>x<H>[@<Hz>]\"" },
        "max_refresh": { "type": "number", "minimum": 1 },
        "placement": { "type": "string", "enum": ["right_of_primary", "left_of_primary", "above_primary", "below_primary"] },
        "grace_ms": { "type": "integer", "minimum": 0 }
    });
    let processes = json!({ "type": "array", "items": { "type": "string", "minLength": 1 } });
    let policy = json!({ "type": "string", "enum": ["auto", "confirm", "disabled"] });
    let session_timeout_min = json!({ "type": "integer", "minimum": 0 });
    let match_current_user_only = json!({ "type": "boolean" });
    let ui = json!({
        "tray": { "type": "boolean" },
        "notify": { "type": "boolean" },
        "language": { "type": "string", "enum": ["auto", "tr", "en"] },
        "theme": { "type": "string", "enum": ["auto", "light", "dark"] }
    });

    let mut properties = json!({
        "triggers_processes": processes,
        "triggers_poll_ms": poll_ms,
        "automation_policy": policy,
        "session_timeout_min": session_timeout_min,
        "match_current_user_only": match_current_user_only
    });
    for section in [&general, &poster, &mirror, &ui] {
        for (key, field) in section.as_object().into_iter().flatten() {
            properties[key] = field.clone();
        }
    }
    let triggers = json!({
        "processes": processes,
        "poll_ms": poll_ms,
        "policy": policy,
        "session_timeout_min": session_timeout_min,
        "match_current_user_only": match_current_user_only
    });
    for (key, fields) in [
        ("general", general),
        ("poster", poster),
        ("mirror", mirror),
        ("triggers", triggers),
        ("ui", ui),
    ] {
        properties[key] = json!({
            "type": "object",
            "properties": fields,
            "additionalProperties": false
        });
    }
    json!({
        "type": "object",
        "description": "Partial patch object. Supports both flat keys (e.g. `grace_ms`, `background`, `protection_mode`) and canonical nested TOML sections (`general`, `poster`, `mirror`, `triggers`, `ui`). Unknown fields are rejected.",
        "properties": properties,
        "additionalProperties": false
    })
}

/// Complete MCP tool catalog with descriptive schemas for AI agents (Hermes, Claude, Codex, etc.).
pub fn tool_definitions() -> Vec<Value> {
    let patch_schema = config_patch_schema();
    vec![
        json!({
            "name": "get_status",
            "description": "Query live Perdeon daemon state: active mode (poster|mirror), control mode (auto|manual), active triggers, pending mirror confirmation, poster outputs, pointer confinement status, and snapshot availability.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "list_displays",
            "description": "List connected and disconnected displays with connector names, primary flag, geometries, current/preferred modes, available resolutions, and rotation.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_capabilities",
            "description": "Query runtime OS/display-server capabilities (supported, degraded, permission_required, unsupported) and OS permission status (e.g. macOS Accessibility, Wayland compositor protocols).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_config",
            "description": "Read the current Perdeon configuration as structured JSON.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_config_schema",
            "description": "Return the JSON Schema (Draft 2020-12) describing all Perdeon configuration fields, defaults, ranges, and platform notes.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "validate_config",
            "description": "Validate Perdeon config.toml schema and optionally verify referenced poster/logo files exist.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "check_files": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "preview_config_changes",
            "description": "Dry-run a partial configuration patch and return field-level diff and rendered TOML without modifying disk.",
            "inputSchema": {
                "type": "object",
                "required": ["patch"],
                "properties": {
                    "patch": patch_schema.clone()
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "apply_config",
            "description": "Atomically apply a partial configuration patch (preserving user comments, writing a .bak backup for rollback) and optionally reload the running daemon.",
            "inputSchema": {
                "type": "object",
                "required": ["patch"],
                "properties": {
                    "patch": patch_schema,
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true },
                    "require_existing_files": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_mode",
            "description": "Switch the running Perdeon daemon live display mode (auto, poster, or mirror). Note: switching to mirror exposes primary screen contents on secondary displays.",
            "inputSchema": {
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": { "type": "string", "enum": ["auto", "poster", "mirror"] }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "toggle",
            "description": "Toggle the running Perdeon daemon between poster and mirror mode (switches control mode to manual).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "reload",
            "description": "Live-reload config.toml and poster assets in the running Perdeon daemon.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "confirm_mirror",
            "description": "Approve a pending mirror transition while automation policy is set to `confirm`, keeping Auto mode active so Perdeon returns to poster when the trigger ends.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "session_start",
            "description": "Signal an external presentation/remote session start trigger to the running daemon.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "session_end",
            "description": "Signal an external session end trigger to the running daemon (honoring grace_ms before returning to poster).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "set_poster",
            "description": "Configure poster outputs, background image, transparent PNG logo, scaling, color, evacuation, and curtain protection_mode (standard|strict) non-destructively.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "poster_outputs": poster_outputs_schema(),
                    "background": { "type": "string" },
                    "video_speed": { "type": "integer", "minimum": 25, "maximum": 200 },
                    "video_muted": { "type": "boolean" },
                    "video_paused": { "type": "boolean" },
                    "video_loop": { "type": "boolean" },
                    "logo": { "type": "string" },
                    "clear_logo": { "type": "boolean" },
                    "logo_width": { "type": "string", "description": "e.g. \"24%\" or \"640px\"" },
                    "logo_position": { "type": "string", "enum": ["center", "top-left", "top-center", "top-right", "center-left", "center-right", "bottom-left", "bottom-center", "bottom-right"] },
                    "fit": { "type": "string", "enum": ["zoom", "fit", "stretch", "center"] },
                    "background_color": { "type": "string", "description": "Hex color like #101014" },
                    "protection_mode": { "type": "string", "enum": ["standard", "strict"] },
                    "evacuate_windows": { "type": "boolean" },
                    "window_mode": { "type": "string", "enum": ["ewmh-below", "strict-above", "desktop", "override"] },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_pointer_policy",
            "description": "Set pointer confinement policy (block_poster_outputs, primary_only, or disabled).",
            "inputSchema": {
                "type": "object",
                "required": ["policy"],
                "properties": {
                    "policy": { "type": "string", "enum": ["block_poster_outputs", "primary_only", "disabled"] },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_automation_policy",
            "description": "Configure automation policy (auto|confirm|disabled), grace_ms, poll_ms, session_timeout_min, and match_current_user_only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "policy": { "type": "string", "enum": ["auto", "confirm", "disabled"] },
                    "grace_ms": { "type": "integer", "minimum": 0 },
                    "poll_ms": { "type": "integer", "minimum": 50 },
                    "session_timeout_min": { "type": "integer", "minimum": 0 },
                    "match_current_user_only": { "type": "boolean" },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_triggers",
            "description": "List configured process triggers, structured priority rules, grace_ms delay, automation policy, and UID filter settings.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "add_trigger",
            "description": "Add a process trigger (e.g. \"remmina\") and optionally update grace_ms delay before returning to poster mode.",
            "inputSchema": {
                "type": "object",
                "required": ["process"],
                "properties": {
                    "process": { "type": "string", "minLength": 1 },
                    "grace_ms": { "type": "integer", "minimum": 0 },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "remove_trigger",
            "description": "Remove a process trigger without altering other settings.",
            "inputSchema": {
                "type": "object",
                "required": ["process"],
                "properties": {
                    "process": { "type": "string", "minLength": 1 },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_profiles",
            "description": "List all named display/poster profiles saved in Perdeon configuration.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "set_profile",
            "description": "Create a named display/poster profile, or update the given fields of an existing one, without modifying active settings.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "description": { "type": "string" },
                    "background": { "type": "string" },
                    "logo": { "type": "string" },
                    "clear_logo": { "type": "boolean" },
                    "fit": { "type": "string", "enum": ["zoom", "fit", "stretch", "center"] },
                    "protection_mode": { "type": "string", "enum": ["standard", "strict"] },
                    "pointer_policy": { "type": "string", "enum": ["block_poster_outputs", "primary_only", "disabled"] },
                    "dry_run": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "remove_profile",
            "description": "Delete a named profile from configuration.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "dry_run": { "type": "boolean", "default": false }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "apply_profile",
            "description": "Apply a named profile override onto active Perdeon settings (supports dry_run and rollback).",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "dry_run": { "type": "boolean", "default": false },
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "rollback",
            "description": "Atomically restore the previous Perdeon configuration backup (.bak) and optionally reload the daemon. The replaced configuration is kept in the file named by `replaced_config_path`. The backup stays, so a repeated rollback changes nothing and answers `rolled_back: false`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "reload": { "type": "boolean", "default": true }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "diagnose",
            "description": "Run local diagnostics: config validity, backup availability, IPC reachability, display server detection, capabilities, and OS permission checks.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
    ]
}
