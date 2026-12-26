use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use perdeon::config::{Config, PosterOutputsSpec};
use perdeon::mcp::{handle_mcp_request, tool_definitions, McpContext};
use serde_json::{json, Value};
use tempfile::TempDir;

mod common;

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_perdeon")
}

#[test]
fn cli_agent_workflow_configures_poster_remmina_trigger_and_grace_without_gui() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");
    let bg_path = dir.path().join("poster-bg.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([20, 30, 50, 255]))
        .save(&bg_path)
        .unwrap();

    // 1. Set second monitor as poster display & set background image (JSON envelope)
    let out1 = Command::new(bin_path())
        .args([
            "--json",
            "--config",
            cfg_path.to_str().unwrap(),
            "poster",
            "set",
            "--outputs",
            "HDMI-2",
            "--background",
            bg_path.to_str().unwrap(),
            "--protection-mode",
            "strict",
            "--reload=false",
        ])
        .output()
        .unwrap();
    assert!(
        out1.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let v1: Value = serde_json::from_slice(&out1.stdout).unwrap();
    assert_eq!(v1["api_version"], "1.0");
    assert_eq!(v1["ok"], true);

    // 2. Add remmina trigger with 3-second grace period (3000 ms)
    let out2 = Command::new(bin_path())
        .args([
            "--json",
            "--config",
            cfg_path.to_str().unwrap(),
            "trigger",
            "add",
            "remmina",
            "--grace-ms",
            "3000",
            "--reload=false",
        ])
        .output()
        .unwrap();
    assert!(out2.status.success());

    // 3. Validate config + check resulting fields
    let out3 = Command::new(bin_path())
        .args([
            "--json",
            "--config",
            cfg_path.to_str().unwrap(),
            "config",
            "validate",
        ])
        .output()
        .unwrap();
    assert!(out3.status.success());
    let v3: Value = serde_json::from_slice(&out3.stdout).unwrap();
    assert_eq!(v3["data"]["valid"], true);

    let loaded = Config::load(&cfg_path).unwrap();
    assert_eq!(
        loaded.general.poster_outputs,
        PosterOutputsSpec::Outputs(vec!["HDMI-2".into()])
    );
    assert_eq!(loaded.poster.background, bg_path.display().to_string());
    assert!(loaded.triggers.processes.contains(&"remmina".to_string()));
    assert_eq!(loaded.mirror.grace_ms, 3000);

    // 4. Schema and capabilities commands return valid JSON
    let schema_out = Command::new(bin_path())
        .args(["config", "schema"])
        .output()
        .unwrap();
    assert!(schema_out.status.success());
    let schema: Value = serde_json::from_slice(&schema_out.stdout).unwrap();
    assert!(schema["$schema"]
        .as_str()
        .unwrap()
        .contains("json-schema.org"));

    let caps_out = Command::new(bin_path())
        .args(["--json", "capabilities"])
        .output()
        .unwrap();
    assert!(caps_out.status.success());
    let caps: Value = serde_json::from_slice(&caps_out.stdout).unwrap();
    assert_eq!(caps["ok"], true);
    assert!(caps["data"]["monitor_discovery"]["state"].is_string());

    // 5. Meaningful structured exit code on invalid config (code 3)
    let broken_cfg = dir.path().join("broken.toml");
    fs::write(&broken_cfg, "[general\ninvalid").unwrap();
    let bad_out = Command::new(bin_path())
        .args([
            "--json",
            "--config",
            broken_cfg.to_str().unwrap(),
            "config",
            "validate",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_out.status.code(), Some(3));
    let bad_json: Value = serde_json::from_slice(&bad_out.stdout).unwrap();
    assert_eq!(bad_json["ok"], false);
    assert_eq!(bad_json["error"]["code"], "CONFIG_PARSE_ERROR");
}

#[tokio::test]
async fn mcp_protocol_and_all_tools_satisfy_contract_and_security_boundaries() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");
    let ctx = McpContext::new(cfg_path.clone(), Some(common::ipc_endpoint(&dir, "nope")));

    // 1. Initialize & notifications/initialized
    let init = handle_mcp_request(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "perdeon");

    // Notification returns None (JSON-RPC 2.0)
    assert!(handle_mcp_request(
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        &ctx
    )
    .await
    .is_none());

    // 2. Verify all 18 expected tools exist and ZERO shell/arbitrary-fs tools exist
    let tools = tool_definitions();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "get_status",
        "list_displays",
        "get_capabilities",
        "get_config",
        "get_config_schema",
        "validate_config",
        "preview_config_changes",
        "apply_config",
        "set_mode",
        "set_poster",
        "set_pointer_policy",
        "list_triggers",
        "add_trigger",
        "remove_trigger",
        "list_profiles",
        "apply_profile",
        "rollback",
        "diagnose",
    ] {
        assert!(names.contains(&expected), "Missing MCP tool {expected}");
    }
    assert!(!names
        .iter()
        .any(|n| n.contains("exec") || n.contains("shell") || n.contains("write_file")));

    // 3. Execute agent workflow via MCP: set_poster + add_trigger (remmina, 3000ms) + diagnose + rollback
    let set_p = handle_mcp_request(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "set_poster",
                "arguments": {
                    "poster_outputs": ["HDMI-2"],
                    "background_color": "#1D2F38",
                    "protection_mode": "strict",
                    "reload": false
                }
            }
        }),
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(set_p["result"]["isError"], false);

    let add_t = handle_mcp_request(
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "add_trigger",
                "arguments": {
                    "process": "remmina",
                    "grace_ms": 3000,
                    "reload": false
                }
            }
        }),
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(add_t["result"]["isError"], false);
    assert_eq!(Config::load(&cfg_path).unwrap().mirror.grace_ms, 3000);

    // Rollback restores state prior to add_trigger (grace_ms back to 2000!)
    let rb = handle_mcp_request(
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "rollback", "arguments": { "reload": false } }
        }),
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(rb["result"]["isError"], false);
    assert_eq!(Config::load(&cfg_path).unwrap().mirror.grace_ms, 2000);

    // Diagnose returns structured checks
    let diag = handle_mcp_request(
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "diagnose", "arguments": {} }
        }),
        &ctx,
    )
    .await
    .unwrap();
    assert_eq!(diag["result"]["isError"], false);
    assert!(diag["result"]["structuredContent"]["capabilities"].is_object());
}

#[test]
fn mcp_stdio_binary_handles_live_jsonrpc_over_stdin_stdout() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    let mut child = Command::new(bin_path())
        .args(["--config", cfg_path.to_str().unwrap(), "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn perdeon mcp");

    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_config_schema","arguments":{}}})
        )
        .unwrap();
    }

    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON-RPC line"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 26);
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"]["isError"], false);
}
