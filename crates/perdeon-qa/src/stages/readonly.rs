//! Read-only stage: exercises perdeon without a daemon, a window or a layout change.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};

use crate::console::Console;
use crate::guarded::{record_capabilities, record_displays, record_version};
use crate::perdeon::{Perdeon, Reply};
use crate::report::{Recorder, Status};
use crate::{host, interrupt, testcard};

const MCP_TOOLS: usize = 26;
const BASE_CONFIG: &str = "# perdeon-qa: bu satır geri almadan sonra da aynen kalmalı\n\
    schema_version = 1\n\n\
    [mirror]\n\
    grace_ms = 2000   # satır sonu notu\n";
const PATCH: &str = r#"{"mirror":{"grace_ms":3210}}"#;

struct Readonly<'a> {
    ui: &'a Console,
    rec: &'a Recorder,
    perdeon: Perdeon,
}

pub fn run(ui: &Console, rec: &Recorder, bin: &Path) -> Result<()> {
    ui.heading(
        "Salt okunur test: hiçbir şey değiştirilmez",
        "Read-only test: nothing is changed",
    );
    let user_config = host::user_config_path();
    let own_config = || user_config.as_deref().map(host::fingerprint);
    let before = own_config();
    rec.update(|r| r.safety.consent = "not_required".into());

    let s = Readonly {
        ui,
        rec,
        perdeon: Perdeon::new(bin)?,
    };
    let config = s.write_config("ayar.toml")?;
    let steps: [(&'static str, &dyn Fn() -> Result<String>); 9] = [
        ("binary_version", &|| s.version()),
        ("config_schema", &|| s.schema(&config)),
        ("capabilities", &|| s.capabilities()),
        ("displays", &|| s.displays()),
        ("diagnose", &|| s.diagnose(&config)),
        ("poster_preview", &|| s.preview()),
        ("config_roundtrip", &|| s.config_roundtrip()),
        ("mcp_contract", &|| s.mcp(&config)),
        ("unicode_config_path", &|| s.unicode_path()),
    ];
    for (id, step) in steps {
        if interrupt::requested() {
            s.note(
                "stage_interrupted",
                Status::Fail,
                Duration::ZERO,
                "stopped by the user",
            );
            break;
        }
        s.check(id, step);
    }

    let traces = s.perdeon.daemon_traces();
    let status = if traces.is_empty() {
        Status::Pass
    } else {
        Status::Fail
    };
    let detail = if traces.is_empty() {
        "no lock, state file or control socket was created".to_string()
    } else {
        format!("unexpected daemon files: {}", traces.join(", "))
    };
    s.note("no_leftover_process", status, Duration::ZERO, &detail);

    let untouched = before == own_config();
    rec.update(|r| r.safety.user_config_untouched = Some(untouched));
    let (status, detail) = if untouched {
        (Status::Pass, "fingerprint before and after is identical")
    } else {
        (
            Status::Fail,
            "the user's config file changed during the test",
        )
    };
    s.note("user_config_untouched", status, Duration::ZERO, detail);
    Ok(())
}

/// Marks a result as "does not apply here" instead of a failure.
#[derive(Debug)]
struct Skip(String);

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Skip {}

fn expect_ok(what: &str, reply: Reply) -> Result<Value> {
    ensure!(reply.ok, "{what} failed: {}", reply.describe());
    Ok(reply.data)
}

impl Readonly<'_> {
    fn note(&self, id: &'static str, status: Status, took: Duration, detail: &str) {
        self.ui.check(&self.rec.check(id, status, took, detail));
    }

    fn check(&self, id: &'static str, step: &dyn Fn() -> Result<String>) {
        let started = Instant::now();
        let (status, detail) = match step() {
            Ok(detail) => (Status::Pass, detail),
            Err(err) if err.is::<Skip>() => (Status::Skip, err.to_string()),
            Err(err) => (Status::Fail, format!("{err:#}")),
        };
        self.note(id, status, started.elapsed(), &detail);
    }

    fn write_config(&self, name: &str) -> Result<PathBuf> {
        let path = self.perdeon.dir().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("create config directory")?;
        }
        std::fs::write(&path, BASE_CONFIG).context("write config")?;
        Ok(path)
    }

    fn version(&self) -> Result<String> {
        let out = self.perdeon.version()?;
        ensure!(out.ok(), "{}; {}", out.ending(), out.tail());
        let version = record_version(self.rec, &out.stdout).context("no version printed")?;
        ensure!(
            version.split('.').count() >= 3,
            "unexpected version text: {version}"
        );
        Ok(format!("version {version}"))
    }

    fn schema(&self, config: &Path) -> Result<String> {
        let schema = expect_ok(
            "config schema",
            self.perdeon.call(config, &["config", "schema"]),
        )?;
        let sections = schema["properties"]
            .as_object()
            .context("schema has no properties")?;
        for section in ["general", "poster", "mirror", "triggers"] {
            ensure!(sections.contains_key(section), "schema lacks [{section}]");
        }
        Ok(format!("{} top-level properties", sections.len()))
    }

    fn capabilities(&self) -> Result<String> {
        let data = expect_ok("capabilities", self.perdeon.query(&["capabilities"]))?;
        record_capabilities(self.rec, &data);
        for key in [
            "monitor_discovery",
            "layout_change",
            "mirroring",
            "poster_surface",
            "pointer_confinement",
        ] {
            ensure!(
                data[key]["state"].is_string(),
                "capability {key} is missing"
            );
        }
        let state = |key: &str| data[key]["state"].as_str().unwrap_or("?").to_string();
        Ok(format!(
            "mirroring {}, poster {}, pointer {}",
            state("mirroring"),
            state("poster_surface"),
            state("pointer_confinement")
        ))
    }

    fn displays(&self) -> Result<String> {
        let reply = self.perdeon.query(&["displays"]);
        let discovery = self
            .rec
            .snapshot()
            .capabilities
            .get("monitor_discovery")
            .cloned();
        if !reply.ok && discovery.as_deref() == Some("unsupported") {
            let why = format!(
                "no desktop session here, reported honestly: {}",
                reply.error_code
            );
            return Err(Skip(why).into());
        }
        let data = expect_ok("displays", reply)?;
        let slots = record_displays(self.rec, &data);
        let connected = slots.iter().filter(|s| s.connected).count();
        ensure!(connected > 0, "no connected display was found");
        let again = expect_ok("displays", self.perdeon.query(&["displays"]))?;
        ensure!(again == data, "the display list changed between two reads");
        Ok(format!("{connected} connected, stable across two reads"))
    }

    fn diagnose(&self, config: &Path) -> Result<String> {
        let data = expect_ok("diagnose", self.perdeon.call(config, &["diagnose"]))?;
        ensure!(
            data["config_valid"] == true,
            "test config reported as invalid"
        );
        ensure!(
            data["daemon_reachable"] == false,
            "a daemon answered inside the private sandbox"
        );
        let checks = data["checks"].as_array().map_or(0, Vec::len);
        Ok(format!(
            "{checks} diagnostic entries, no daemon in the sandbox"
        ))
    }

    fn preview(&self) -> Result<String> {
        const SIZE: (u32, u32) = (1280, 720);
        let poster = self.perdeon.dir().join("test-poster.png");
        testcard::write(&poster)?;
        let config = self.perdeon.dir().join("preview.toml");
        let quoted = serde_json::to_string(&poster.to_string_lossy())?;
        std::fs::write(&config, super::guarded_config(&quoted, "disabled"))?;
        let target = self.perdeon.dir().join("önizleme.png");
        let target_text = target.to_string_lossy();
        let args = ["preview", "--output", &target_text, "--size", "1280x720"];
        expect_ok("preview", self.perdeon.call(&config, &args))?;

        let picture = image::open(&target)
            .context("open rendered preview")?
            .to_rgb8();
        ensure!(
            picture.dimensions() == SIZE,
            "wrong size {:?}",
            picture.dimensions()
        );
        let close = |x: u32, y: u32, want: image::Rgb<u8>| {
            let got = picture.get_pixel(x, y).0;
            got.iter().zip(want.0).all(|(a, b)| a.abs_diff(b) <= 24)
        };
        ensure!(close(2, 2, testcard::FRAME), "the white frame is missing");
        ensure!(
            close(40, SIZE.1 / 2, testcard::BACKGROUND),
            "the background colour is wrong"
        );
        Ok("1280x720, colours match the synthetic picture".into())
    }

    fn config_roundtrip(&self) -> Result<String> {
        let config = self.write_config("gidis-donus.toml")?;
        let original = std::fs::read(&config)?;
        let call = |args: &[&str]| self.perdeon.call(&config, args);

        let diff = expect_ok("diff", call(&["config", "diff", "--patch-json", PATCH]))?;
        ensure!(
            diff.to_string().contains("3210"),
            "diff does not mention the new value"
        );
        ensure!(
            std::fs::read(&config)? == original,
            "diff modified the file"
        );

        let apply = ["config", "apply", "--patch-json", PATCH, "--reload=false"];
        expect_ok("apply", call(&apply))?;
        let applied = std::fs::read_to_string(&config)?;
        ensure!(applied.contains("3210"), "the new value was not written");
        for comment in ["# perdeon-qa:", "# satır sonu notu"] {
            ensure!(
                applied.contains(comment),
                "apply lost the comment \"{comment}\""
            );
        }
        expect_ok("validate", call(&["config", "validate"]))?;
        expect_ok("rollback", call(&["config", "rollback", "--reload=false"]))?;
        ensure!(
            std::fs::read(&config)? == original,
            "rollback did not restore the file byte for byte"
        );
        Ok("diff is read-only, apply keeps comments, rollback is byte-exact".into())
    }

    fn mcp(&self, config: &Path) -> Result<String> {
        let call = |id: u32, name: &str| {
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                   "params": {"name": name, "arguments": {}}})
        };
        let requests = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "perdeon-qa", "version": env!("CARGO_PKG_VERSION")}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            call(3, "get_config"),
            call(4, "no_such_tool"),
            call(5, "get_status"),
        ];
        let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
        let out = self.perdeon.mcp(config, &input)?;
        ensure!(out.ok(), "{}; {}", out.ending(), out.tail());
        check_mcp_replies(&out.stdout)
    }

    fn unicode_path(&self) -> Result<String> {
        let config = self.write_config("Ünlü Klasör ğüşıöç/benim ayarım.toml")?;
        let call = |args: &[&str]| self.perdeon.call(&config, args);
        let diagnosis = expect_ok("diagnose", call(&["diagnose"]))?;
        ensure!(diagnosis["config_exists"] == true, "the file was not found");
        let apply = ["config", "apply", "--patch-json", PATCH, "--reload=false"];
        expect_ok("apply", call(&apply))?;
        let data = expect_ok("get", call(&["config", "get"]))?;
        ensure!(
            data["mirror"]["grace_ms"] == 3210,
            "the change was not read back"
        );
        Ok("read, changed and read back".into())
    }
}

/// Checks every line `perdeon mcp` printed: framing, tool count, one success and two honest errors.
fn check_mcp_replies(stdout: &str) -> Result<String> {
    let replies: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).context("stdout contains a line that is not JSON"))
        .collect::<Result<_>>()?;
    ensure!(
        replies.len() == 5,
        "expected 5 replies, got {}",
        replies.len()
    );
    let reply = |id: u32| {
        replies
            .iter()
            .find(|r| r["id"] == id)
            .with_context(|| format!("no reply to request {id}"))
    };
    ensure!(
        reply(1)?["result"]["serverInfo"]["name"] == "perdeon",
        "initialize did not identify the server"
    );
    let tools = reply(2)?["result"]["tools"].as_array().map_or(0, Vec::len);
    ensure!(
        tools == MCP_TOOLS,
        "expected {MCP_TOOLS} tools, got {tools}"
    );
    let config = &reply(3)?["result"];
    ensure!(
        config["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("grace_ms"))
            && config["isError"] != true,
        "get_config returned no configuration"
    );
    ensure!(
        reply(4)?["error"]["code"].is_i64(),
        "an unknown tool was accepted"
    );
    let status = &reply(5)?["result"];
    ensure!(
        status["isError"] == true && status.to_string().contains("DAEMON_NOT_RUNNING"),
        "get_status without a daemon did not return a proper error"
    );
    Ok(format!(
        "{tools} tools, get_config works, failing calls return proper errors"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(tools: usize, status_is_error: bool) -> String {
        [
            json!({"id": 1, "result": {"serverInfo": {"name": "perdeon"}}}),
            json!({"id": 2, "result": {"tools": vec![json!({}); tools]}}),
            json!({"id": 3, "result": {"content": [{"text": "grace_ms"}]}}),
            json!({"id": 4, "error": {"code": -32602}}),
            json!({"id": 5, "result": {"isError": status_is_error, "content": [{"text": "DAEMON_NOT_RUNNING"}]}}),
        ]
        .iter()
        .map(|v| format!("{v}\n"))
        .collect()
    }

    #[test]
    fn mcp_contract_accepts_a_complete_transcript() {
        assert!(check_mcp_replies(&transcript(26, true)).is_ok());
    }

    #[test]
    fn mcp_contract_rejects_wrong_counts_noise_and_fake_success() {
        assert!(check_mcp_replies(&transcript(25, true)).is_err());
        assert!(check_mcp_replies(&transcript(26, false)).is_err());
        let noisy = format!("Hello\n{}", transcript(26, true));
        let error = check_mcp_replies(&noisy).unwrap_err().to_string();
        assert!(error.contains("not JSON"));
        assert!(check_mcp_replies("").is_err());
    }
}
