//! Regression tests for config file safety and MCP argument strictness found while qualifying 0.3.0.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use perdeon::config::{
    config_backup_path, AutomationRule, Config, ProfileOverride, RuleAction, RuleTrigger,
};
use perdeon::core::control::{apply_patch_to_config, ConfigPatch, ControlService, ErrorCode};
use perdeon::mcp::{handle_mcp_request, tool_definitions, McpContext};
use serde_json::{json, Value};
use tempfile::TempDir;

/// Comments in every place TOML allows them.
const COMMENTED: &str = r##"# Top comment
[general]
# Above a key
primary = "auto" # behind a value
poster_outputs = [
    "HDMI-1", # left wall
    # above an entry
    "HDMI-2", # right wall
]

[poster]
background = ""
# Transparent PNG, optional
logo = "/srv/logo.png"
background_color = "#ABC" # short form

[mirror]
grace_ms = 2000 # behind the changed value

[triggers]
processes = [
    "xfreerdp3", # FreeRDP
    "remmina" # Remmina
]

# Above rule one
[[triggers.rules]]
name = "one" # behind a rule field
# Above a rule field
priority = 10
[triggers.rules.when]
type = "process"
name = "vlc" # inside a rule condition
[triggers.rules.action]
type = "mirror"

# Above rule two
[[triggers.rules]]
name = "two"
when = { type = "external_session" }
action = { type = "poster" }

# ===== Profiles =====

# Above the evening profile
[profiles.evening] # behind a header
# Inside the evening profile
fit = "fit"
description = "Evening" # behind a profile field

# Above the work profile
[profiles.work]
fit = "zoom"

# Last line
"##;

fn comments(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let start = if line.trim_start().starts_with('#') {
                line.find('#')
            } else {
                line.find(" # ").map(|i| i + 1)
            };
            start.map(|i| line[i..].trim_end().to_string())
        })
        .collect()
}

fn missing_comments(before: &str, after: &str) -> Vec<String> {
    let after = comments(after);
    comments(before)
        .into_iter()
        .filter(|c| !after.contains(c))
        .collect()
}

fn config_with(text: &str) -> (TempDir, PathBuf, ControlService) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, text).unwrap();
    let svc = ControlService::new(path.clone());
    (dir, path, svc)
}

fn patch(value: Value) -> ConfigPatch {
    ConfigPatch::from_json_value(&value).unwrap()
}

#[test]
fn video_controls_are_typed_and_switching_files_starts_muted() {
    let current = Config::default();
    assert!(current.poster.video_muted && current.poster.video_loop);
    assert!(!current.poster.video_paused);
    assert_eq!(current.poster.video_speed, 100);
    let change = |cfg: &Config, v: Value| apply_patch_to_config(cfg, &patch(json!({"poster":v})));
    let first = change(
        &current,
        json!({"background":"file.mov","video_speed":25,
        "video_loop":false, "video_paused":true, "video_muted":false}),
    )
    .unwrap();
    let kept = change(&first, json!({"video_speed":200})).unwrap();
    assert!(kept.poster.video_paused && !kept.poster.video_muted && !kept.poster.video_loop);
    let next = change(&kept, json!({"background":"other.mp4"})).unwrap();
    assert!(next.poster.video_muted && !next.poster.video_paused);
    for speed in [0, 24, 201, 65535] {
        assert!(change(&next, json!({"video_speed":speed})).is_err());
    }
    for invalid in [
        "perdeon:unknown",
        "https://example.invalid/a.mp4",
        "//host/share/movie.mkv",
        r"\\host\share\file.mov",
    ] {
        assert!(
            change(&next, json!({"background":invalid})).is_err(),
            "{invalid}"
        );
    }
    // On Windows a UNC prefix ends at the share name, even if it looks like a filename.
    for root in ["//host/movie.mkv", r"\\host\file.mov"] {
        let result = change(&next, json!({"background":root}));
        if cfg!(windows) {
            assert!(Path::new(root).file_name().is_none());
            assert!(!result.is_ok_and(|cfg| cfg.poster.is_video()), "{root}");
        } else {
            assert!(result.is_err(), "{root}");
        }
    }
    let builtin = change(&next, json!({"background":"perdeon:dusk"})).unwrap();
    assert!(builtin.poster.is_video() && builtin.poster.background_path().is_none());
    assert!(builtin.validate_files().is_ok());
    assert!(ConfigPatch::from_json_value(&json!({"updates":{"auto_check":true}})).is_err());
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---------------------------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------------------------

#[test]
fn a_write_changes_only_the_requested_line() {
    let (_dir, path, svc) = config_with(COMMENTED);
    svc.migrate_config(false).unwrap();
    svc.apply_patch(&patch(json!({ "grace_ms": 2100 })), false, false)
        .unwrap();
    let before = read(&path);
    assert_eq!(missing_comments(COMMENTED, &before), Vec::<String>::new());

    svc.apply_patch(&patch(json!({ "grace_ms": 2200 })), false, false)
        .unwrap();
    let after = read(&path);
    let changed: Vec<(&str, &str)> = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(
        changed,
        [(
            "grace_ms = 2100 # behind the changed value",
            "grace_ms = 2200 # behind the changed value"
        )]
    );
    assert_eq!(before.lines().count(), after.lines().count());
    assert!(after.contains("background_color = \"#ABC\""));
}

#[test]
fn comments_survive_changes_to_the_list_rule_or_profile_around_them() {
    let (_dir, path, svc) = config_with(COMMENTED);

    svc.add_process_trigger("vlc", false).unwrap();
    svc.upsert_rule(
        AutomationRule {
            name: "one".into(),
            enabled: false,
            priority: 77,
            when: RuleTrigger::Process { name: "mpv".into() },
            action: RuleAction::Poster,
        },
        false,
    )
    .unwrap();
    svc.upsert_rule(
        AutomationRule {
            name: "three".into(),
            enabled: true,
            priority: 5,
            when: RuleTrigger::ExternalSession,
            action: RuleAction::Mirror,
        },
        false,
    )
    .unwrap();
    svc.upsert_profile(
        "evening",
        ProfileOverride {
            description: Some("Late evening".into()),
            fit: Some(perdeon::config::FitMode::Center),
            clear_logo: Some(true),
            ..Default::default()
        },
        false,
    )
    .unwrap();
    svc.upsert_profile("new", ProfileOverride::default(), false)
        .unwrap();
    svc.apply_patch(&patch(json!({ "logo": null })), false, false)
        .unwrap();

    let text = read(&path);
    assert_eq!(
        missing_comments(COMMENTED, &text),
        Vec::<String>::new(),
        "\n{text}"
    );
    assert!(text.contains("name = \"mpv\" # inside a rule condition"));
    assert!(text.contains("description = \"Late evening\" # behind a profile field"));

    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.triggers.processes, ["xfreerdp3", "remmina", "vlc"]);
    let names: Vec<&str> = cfg.triggers.rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["one", "two", "three"]);
    assert_eq!(cfg.triggers.rules[0].priority, 77);
    assert_eq!(
        cfg.profiles.keys().collect::<Vec<_>>(),
        ["evening", "new", "work"]
    );
    assert_eq!(cfg.poster.logo, None);
}

#[test]
fn removing_an_entry_leaves_the_other_comments_where_they_belong() {
    let (_dir, path, svc) = config_with(COMMENTED);
    svc.remove_process_trigger("xfreerdp3", false).unwrap();
    svc.apply_patch(
        &patch(json!({ "poster_outputs": ["HDMI-2"] })),
        false,
        false,
    )
    .unwrap();
    svc.remove_profile("evening", false).unwrap();

    let text = read(&path);
    assert_eq!(
        missing_comments(COMMENTED, &text),
        [
            "# left wall",
            "# FreeRDP",
            "# Above the evening profile",
            "# behind a header",
            "# Inside the evening profile",
            "# behind a profile field"
        ],
        "\n{text}"
    );
    assert!(
        text.contains("    # above an entry\n    \"HDMI-2\", # right wall\n]"),
        "\n{text}"
    );
    assert!(text.contains("    \"remmina\" # Remmina\n]"), "\n{text}");
    assert!(
        text.contains("# ===== Profiles =====\n\n# Above the work profile\n[profiles.work]"),
        "\n{text}"
    );

    svc.remove_profile("work", false).unwrap();
    let text = read(&path);
    assert!(text.contains("# ===== Profiles ====="), "\n{text}");
    assert!(text.trim_end().ends_with("# Last line"), "\n{text}");
    assert!(Config::load(&path).unwrap().profiles.is_empty());
}

#[test]
fn list_edits_keep_order_and_layout() {
    let layouts = [
        "processes = [\"a\", \"b\", \"c\"]",
        "processes = [ \"a\", \"b\", \"c\", ]",
        "processes = [\n  \"a\",\n  \"b\",\n  \"c\"\n]",
        "processes = [\n  \"a\", # ca\n  # above b\n  \"b\", # cb\n  \"c\", # cc\n  # end\n]",
        "processes = [\n  \"a\", \"b\", # two\n  \"c\"]",
        "processes = [\"a\", # ca\n  \"b\",\n  \"c\"]",
    ];
    let targets: [&[&str]; 9] = [
        &["b", "c"],
        &["a", "c"],
        &["a", "b"],
        &[],
        &["a", "b", "c", "d", "e"],
        &["x", "a", "b", "c"],
        &["a", "x", "b", "c"],
        &["c", "a", "b"],
        &["x", "y"],
    ];
    for layout in layouts {
        for target in targets {
            let (_dir, path, svc) = config_with(&format!("[triggers]\n{layout}\n"));
            svc.apply_patch(
                &patch(json!({ "triggers_processes": target })),
                false,
                false,
            )
            .unwrap_or_else(|e| panic!("{layout} -> {target:?}: {e}"));
            let cfg = Config::load(&path).unwrap();
            assert_eq!(cfg.triggers.processes, target, "{layout}");
        }
    }

    let (_dir, path, svc) = config_with("[triggers]\nprocesses = [\"a\", \"b\"]\n");
    svc.add_process_trigger("c", false).unwrap();
    svc.remove_process_trigger("a", false).unwrap();
    assert!(read(&path).contains("processes = [\"b\", \"c\"]\n"));
}

#[test]
fn inline_and_dotted_layouts_can_be_edited() {
    let text = r#"profiles = { work = { fit = "zoom" } }
general = { primary = "auto" }
mirror.grace_ms = 100
triggers.rules = [
    { name = "one", when = { type = "external_session" }, action = { type = "mirror" } }, # first
]
"#;
    let (_dir, path, svc) = config_with(text);
    svc.upsert_profile("home", ProfileOverride::default(), false)
        .unwrap();
    svc.upsert_rule(
        AutomationRule {
            name: "two".into(),
            enabled: true,
            priority: 1,
            when: RuleTrigger::ExternalSession,
            action: RuleAction::Poster,
        },
        false,
    )
    .unwrap();
    svc.apply_patch(&patch(json!({ "grace_ms": 7 })), false, false)
        .unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!(cfg.mirror.grace_ms, 7);
    assert_eq!(cfg.triggers.rules.len(), 2);
    assert_eq!(cfg.profiles.len(), 2);
    assert!(read(&path).contains("# first"));
}

// ---------------------------------------------------------------------------------------------
// Backup, permissions, symlinks, leftovers
// ---------------------------------------------------------------------------------------------

#[test]
fn repeating_an_apply_keeps_the_rollback_target() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    let (_dir, path, svc) = config_with(original);
    let change = patch(json!({ "grace_ms": 9000 }));
    svc.apply_patch(&change, false, false).unwrap();
    svc.apply_patch(&change, false, false).unwrap();
    Config::load(&path).unwrap().save(&path).unwrap();
    assert_eq!(read(&config_backup_path(&path)), original);

    svc.rollback_config().unwrap();
    assert_eq!(read(&path), original);
}

#[test]
fn migration_still_writes_the_version_and_a_backup() {
    let original = "# mine\n[mirror]\ngrace_ms = 7350\n";
    let (_dir, path, svc) = config_with(original);
    assert!(!svc.migrate_config(false).unwrap().already_current);
    assert!(read(&path).starts_with("schema_version = 1\n"));
    assert_eq!(read(&config_backup_path(&path)), original);
    assert!(svc.migrate_config(false).unwrap().already_current);
}

#[test]
fn a_failed_backup_stops_the_write() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    let (dir, path, svc) = config_with(original);
    // A directory in its place makes the backup fail for every user, root included.
    fs::create_dir_all(config_backup_path(&path).join("occupied")).unwrap();

    let err = svc
        .apply_patch(&patch(json!({ "grace_ms": 9000 })), false, false)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ConfigReadError);
    assert!(err.message.contains("config.toml.bak"), "{}", err.message);
    assert_eq!(read(&path), original);
    assert_eq!(
        file_names(dir.path()),
        [".config.toml.lock", "config.toml", "config.toml.bak"]
    );
}

#[test]
fn dry_runs_and_reads_create_nothing() {
    let home = TempDir::new().unwrap();
    let path = home.path().join("perdeon").join("config.toml");
    let svc = ControlService::new(path.clone());
    let change = patch(json!({ "grace_ms": 1 }));

    svc.apply_patch(&change, true, false).unwrap();
    svc.preview_patch(&change).unwrap();
    svc.add_process_trigger("vlc", true).unwrap();
    svc.upsert_profile("p", ProfileOverride::default(), true)
        .unwrap();
    svc.get_config().unwrap();
    assert_eq!(
        svc.rollback_config().unwrap_err().code,
        ErrorCode::BackupNotFound
    );
    assert!(svc.migrate_config(true).is_err());
    assert!(!path.parent().unwrap().exists());

    let (dir, path, svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    svc.apply_patch(&change, true, false).unwrap();
    svc.migrate_config(true).unwrap();
    assert_eq!(file_names(dir.path()), ["config.toml"]);
    assert_eq!(Config::load(&path).unwrap().mirror.grace_ms, 7350);
}

#[test]
fn leftovers_of_killed_writers_are_removed_by_the_next_one() {
    let (dir, _path, svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    for name in [
        ".config.toml.cfg.4242.0.tmp",
        ".config.toml.bak.cfg.4242.7.tmp",
        ".other.toml.cfg.1.0.tmp",
        "config.toml.tmp",
    ] {
        fs::write(dir.path().join(name), "half").unwrap();
    }
    svc.apply_patch(&patch(json!({ "grace_ms": 1 })), false, false)
        .unwrap();
    assert_eq!(
        file_names(dir.path()),
        [
            ".config.toml.lock",
            ".other.toml.cfg.1.0.tmp",
            "config.toml",
            "config.toml.bak",
            "config.toml.tmp"
        ]
    );
}

#[cfg(unix)]
#[test]
fn permissions_survive_a_write_and_a_rollback() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path, svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o7777;
    for wanted in [0o600, 0o640, 0o444] {
        fs::set_permissions(&path, fs::Permissions::from_mode(wanted)).unwrap();
        svc.apply_patch(&patch(json!({ "grace_ms": wanted })), false, false)
            .unwrap();
        assert_eq!(mode(&path), wanted, "config after a write");
        assert_eq!(mode(&config_backup_path(&path)), wanted, "backup");
        svc.rollback_config().unwrap();
        assert_eq!(mode(&path), wanted, "config after a rollback");
    }
}

#[cfg(unix)]
#[test]
fn a_symlinked_config_stays_a_symlink() {
    use std::os::unix::fs::symlink;
    let original = "# from my dotfiles\n[mirror]\ngrace_ms = 7350\n";
    let dir = TempDir::new().unwrap();
    let repo = dir.path().join("dotfiles");
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&config_dir).unwrap();
    let real = repo.join("perdeon.toml");
    let path = config_dir.join("config.toml");
    fs::write(&real, original).unwrap();
    // Two hops, one of them relative, as dotfile managers create them.
    symlink(&real, config_dir.join("hop.toml")).unwrap();
    symlink("hop.toml", &path).unwrap();
    let svc = ControlService::new(path.clone());

    let is_link = || {
        fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    };
    svc.apply_patch(&patch(json!({ "grace_ms": 1 })), false, false)
        .unwrap();
    assert!(is_link());
    assert_eq!(Config::load(&real).unwrap().mirror.grace_ms, 1);
    svc.rollback_config().unwrap();
    assert!(is_link());
    assert_eq!(read(&real), original);
    // The lock lies next to the file it protects, for writers that do not come through the link.
    assert_eq!(file_names(&repo), [".perdeon.toml.lock", "perdeon.toml"]);

    // A broken file is moved aside inside the repository and the link keeps working.
    fs::write(config_backup_path(&path), original).unwrap();
    fs::write(&real, "[mirror\n").unwrap();
    let report = Config::load_or_recover_corrupt(&path).unwrap().unwrap_err();
    assert!(is_link());
    assert_eq!(read(&report.backup_path), "[mirror\n");
    assert_eq!(read(&real), original);

    // The target may be missing, for example while the repository is being restored.
    fs::remove_file(&real).unwrap();
    svc.apply_patch(&patch(json!({ "grace_ms": 3 })), false, false)
        .unwrap();
    assert!(is_link());
    assert_eq!(Config::load(&real).unwrap().mirror.grace_ms, 3);
}

#[test]
fn saving_over_a_broken_file_keeps_a_copy_of_it() {
    let (dir, path, _svc) = config_with("[general\nbroken by hand");
    Config::default().save(&path).unwrap();
    let copy = file_names(dir.path())
        .into_iter()
        .find(|n| n.starts_with("config.toml.corrupt."))
        .expect("a copy of the broken file");
    assert_eq!(read(&dir.path().join(copy)), "[general\nbroken by hand");
    assert!(!config_backup_path(&path).exists());
    Config::load(&path).unwrap();
}

// ---------------------------------------------------------------------------------------------
// Concurrent writers
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_trigger_additions_are_all_kept() {
    let (_dir, path, _svc) = config_with(COMMENTED);
    let path = Arc::new(path);
    let direct: Vec<_> = (0..12)
        .map(|i| {
            let path = Arc::clone(&path);
            thread::spawn(move || {
                ControlService::new((*path).clone())
                    .add_process_trigger_with_grace(&format!("cli-{i}"), Some(1234), false)
                    .unwrap();
            })
        })
        .collect();
    let tools: Vec<_> = (0..12)
        .map(|i| {
            let ctx = context(&path);
            tokio::spawn(async move {
                call(
                    &ctx,
                    "add_trigger",
                    json!({ "process": format!("mcp-{i}"), "reload": false }),
                )
                .await
                .unwrap();
            })
        })
        .collect();
    for t in tools {
        t.await.unwrap();
    }
    for t in direct {
        t.join().unwrap();
    }
    let cfg = Config::load(&path).unwrap();
    for i in 0..12 {
        for name in [format!("cli-{i}"), format!("mcp-{i}")] {
            assert!(cfg.triggers.processes.contains(&name), "lost {name}");
        }
    }
    assert_eq!(cfg.mirror.grace_ms, 1234);
    assert_eq!(
        missing_comments(COMMENTED, &read(&path)),
        Vec::<String>::new()
    );
}

#[test]
fn an_editor_saves_its_own_changes_only() {
    let (_dir, path, svc) = config_with(COMMENTED);
    let base = Config::load(&path).unwrap();
    let mut draft = base.clone();
    draft.poster.fit = perdeon::config::FitMode::Stretch;
    draft.poster.logo = None;
    draft.triggers.processes.retain(|p| p != "remmina");
    draft.triggers.processes.push("from-the-editor".into());

    // Meanwhile another client changes other fields, and the same list.
    svc.add_process_trigger_with_grace("vlc", Some(4000), false)
        .unwrap();
    svc.upsert_profile("new", ProfileOverride::default(), false)
        .unwrap();

    let merged = draft.save_changes_since(&base, &path).unwrap();
    assert_eq!(merged, Config::load(&path).unwrap());
    assert_eq!(merged.poster.fit, perdeon::config::FitMode::Stretch);
    assert_eq!(merged.poster.logo, None);
    assert_eq!(merged.mirror.grace_ms, 4000);
    assert!(merged.profiles.contains_key("new"));
    assert_eq!(
        merged.triggers.processes,
        ["xfreerdp3", "from-the-editor", "vlc"]
    );
}

// ---------------------------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------------------------

fn context(path: &Path) -> McpContext {
    // Nothing listens here, so no test can reach a daemon of this machine.
    let endpoint = path.with_file_name("no-daemon.sock");
    McpContext::new(path.to_path_buf(), Some(endpoint.display().to_string()))
}

/// Returns the tool's structured answer, or its error object.
async fn call(ctx: &McpContext, tool: &str, args: Value) -> Result<Value, Value> {
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": args }
    });
    let reply = handle_mcp_request(request, ctx).await.unwrap();
    let result = &reply["result"];
    if result["isError"] == json!(false) {
        Ok(result["structuredContent"].clone())
    } else {
        let text = result["content"][0]["text"].as_str().unwrap_or("null");
        Err(serde_json::from_str(text).unwrap())
    }
}

#[tokio::test]
async fn every_tool_rejects_arguments_its_schema_does_not_allow() {
    let (dir, path, _svc) = config_with(COMMENTED);
    let ctx = context(&path);
    let mut checked = 0;
    for tool in tool_definitions() {
        let name = tool["name"].as_str().unwrap();
        let schema = &tool["inputSchema"];
        let mut valid = json!({});
        for key in schema["required"].as_array().into_iter().flatten() {
            valid[key.as_str().unwrap()] = match key.as_str().unwrap() {
                "patch" => json!({ "grace_ms": 4242 }),
                "policy" => json!("disabled"),
                "mode" => json!("poster"),
                _ => json!("evening"),
            };
        }

        let mut bad: Vec<Value> = vec![{
            let mut args = valid.clone();
            args["dryRun"] = json!(true);
            args
        }];
        for (key, property) in schema["properties"].as_object().unwrap() {
            let wrong: &[Value] = match property["type"].as_str() {
                Some("boolean") => &[json!("true"), json!("yes"), json!(1), json!(null)],
                Some("integer") => &[
                    json!("soon"),
                    json!(-1),
                    json!(1.5),
                    json!(true),
                    json!(null),
                ],
                Some("string") => &[json!(255), json!(true), json!(["a"]), json!(null)],
                Some("object") => &[json!("x"), json!([]), json!(null)],
                _ => {
                    assert!(property["anyOf"].is_array(), "{name}.{key} has no type");
                    &[
                        json!(5),
                        json!([]),
                        json!("HDMI-1"),
                        json!([1]),
                        json!(null),
                    ]
                }
            };
            for value in wrong {
                let mut args = valid.clone();
                args[key] = value.clone();
                bad.push(args);
            }
        }
        for key in schema["required"].as_array().into_iter().flatten() {
            let mut args = valid.clone();
            args.as_object_mut().unwrap().remove(key.as_str().unwrap());
            bad.push(args);
        }
        for args in bad {
            let err = match call(&ctx, name, args.clone()).await {
                Err(err) => err,
                Ok(ok) => panic!("{name} accepted {args}: {ok}"),
            };
            assert_eq!(err["code"], "INVALID_ARGUMENTS", "{name} {args}: {err}");
            checked += 1;
        }
    }
    assert!(checked > 100, "only {checked} calls were checked");
    assert_eq!(read(&path), COMMENTED);
    assert_eq!(file_names(dir.path()), ["config.toml"]);
}

#[test]
fn every_advertised_patch_value_is_accepted_and_nothing_else() {
    fn samples(field: &str, schema: &Value) -> Vec<Value> {
        if let Some(values) = schema["enum"].as_array() {
            return values.clone();
        }
        if let Some(options) = schema["anyOf"].as_array() {
            return options.iter().flat_map(|o| samples(field, o)).collect();
        }
        let kinds = match &schema["type"] {
            Value::Array(kinds) => kinds.clone(),
            kind => vec![kind.clone()],
        };
        kinds
            .iter()
            .map(|kind| match kind.as_str().unwrap() {
                "string" => json!(match field {
                    "background_color" => "#A0b1C2",
                    "logo_width" => "24%",
                    "restore_mode" => "1920x1080@60",
                    _ => "any text",
                }),
                "integer" => schema["minimum"].clone(),
                "number" => schema["minimum"].clone(),
                "boolean" => json!(true),
                "null" => json!(null),
                "array" => json!(["HDMI-1"]),
                other => panic!("unexpected type {other}"),
            })
            .collect()
    }

    let tools = tool_definitions();
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap();
    let schema = &tool("apply_config")["inputSchema"]["properties"]["patch"];
    assert_eq!(
        schema,
        &tool("preview_config_changes")["inputSchema"]["properties"]["patch"]
    );

    let accept = |value: Value| {
        ConfigPatch::from_json_value(&value)
            .and_then(|patch| apply_patch_to_config(&Config::default(), &patch))
            .unwrap_or_else(|e| panic!("{value} was refused: {e}"));
    };
    let refuse = |value: Value| {
        let err = ConfigPatch::from_json_value(&value).expect_err(&value.to_string());
        assert_eq!(err.code, ErrorCode::InvalidArguments);
    };

    let properties = schema["properties"].as_object().unwrap();
    let mut flat = 0;
    for (key, property) in properties {
        if property["type"] != "object" {
            for value in samples(key, property) {
                accept(json!({ key: value }));
            }
            flat += 1;
            continue;
        }
        for (field, nested) in property["properties"].as_object().unwrap() {
            for value in samples(field, nested) {
                accept(json!({ key: { field: value } }));
            }
        }
        refuse(json!({ key: { "surprise": 1 } }));
        refuse(json!({ key: "x" }));
    }
    refuse(json!({ "surprise": 1 }));

    // The schema leaves no accepted key out: a full patch has as many keys as are advertised.
    let every_field = serde_json::to_value(ConfigPatch {
        logo: Some(None),
        evacuate_windows: Some(None),
        ..Default::default()
    })
    .unwrap();
    let mut accepted: Vec<&String> = every_field.as_object().unwrap().keys().collect();
    accepted.sort();
    let mut advertised: Vec<&String> = properties
        .iter()
        .filter(|(_, p)| p["type"] != "object")
        .map(|(k, _)| k)
        .collect();
    advertised.sort();
    assert_eq!(accepted, advertised);
    assert_eq!(flat, 34);
}

#[test]
fn null_clears_what_can_be_cleared_and_is_refused_elsewhere() {
    let (_dir, path, svc) =
        config_with("[poster]\nlogo = \"/srv/logo.png\"\nevacuate_windows = true\n");
    for value in [
        json!({ "logo": null, "evacuate_windows": null }),
        json!({ "poster": { "logo": null, "evacuate_windows": null } }),
    ] {
        let report = svc.preview_patch(&patch(value)).unwrap();
        let keys: Vec<&str> = report.changes.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["poster.evacuate_windows", "poster.logo"]);
    }
    svc.apply_patch(&patch(json!({ "logo": null })), false, false)
        .unwrap();
    assert_eq!(Config::load(&path).unwrap().poster.logo, None);

    for value in [
        json!({ "grace_ms": null }),
        json!({ "mirror": { "grace_ms": null } }),
    ] {
        let err = ConfigPatch::from_json_value(&value).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidArguments);
    }

    // A patch sent through JSON must not start clearing fields it never mentioned.
    let round_trip: ConfigPatch = serde_json::from_value(
        serde_json::to_value(ConfigPatch {
            grace_ms: Some(1),
            ..Default::default()
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(round_trip.logo, None);
    assert_eq!(round_trip.evacuate_windows, None);
}

/// Runs the real server with a fixed environment and returns its answers to `requests`.
fn run_server(config: &Path, locale: &str, requests: &[Value]) -> Vec<Value> {
    use std::io::Write;
    let home = config.parent().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_perdeon"))
        .args(["--config", config.to_str().unwrap(), "mcp"])
        .env_clear()
        .envs(std::env::var_os("SYSTEMROOT").map(|v| ("SYSTEMROOT", v)))
        .env("HOME", home)
        .env("LANG", locale)
        .env("PERDEON_STATE_DIR", home.join("state"))
        .env("PERDEON_IPC_ENDPOINT", home.join("no-daemon.sock"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for request in requests {
        writeln!(stdin, "{request}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn error_messages_follow_the_configured_language() {
    let apply = |patch: Value| {
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "apply_config", "arguments": { "patch": patch } }
        })
    };
    let validate = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "validate_config", "arguments": {} }
    });
    let requests = [
        apply(json!({ "background_color": "nope!!" })),
        apply(json!({ "poll_ms": 1 })),
        apply(json!({ "background": "/nonexistent/a.png" })),
        validate,
    ];
    let is_turkish = |text: &str| text.chars().any(|c| "çğıöşüÇĞİÖŞÜ".contains(c));

    for (language, locale, turkish) in [
        ("en", "tr_TR.UTF-8", false),
        ("tr", "C.UTF-8", true),
        ("auto", "tr_TR.UTF-8", true),
        ("auto", "C.UTF-8", false),
    ] {
        let (_dir, path, _svc) = config_with(&format!("[ui]\nlanguage = \"{language}\"\n"));
        let answers = run_server(&path, locale, &requests);
        let text = |i: usize| answers[i]["result"]["content"][0]["text"].as_str().unwrap();
        for i in [0, 1, 3] {
            assert_eq!(answers[i]["result"]["isError"], json!(true));
            assert_eq!(is_turkish(text(i)), turkish, "{language}: {}", text(i));
        }
        assert_eq!(answers[2]["result"]["isError"], json!(false));
        assert!(text(3).contains("/nonexistent/a.png"));

        // A file that cannot be loaded still says in which language to complain.
        fs::write(
            &path,
            format!("[poster]\nbackground_color = \"nope!!\"\n[ui]\nlanguage = \"{language}\"\n"),
        )
        .unwrap();
        let answers = run_server(&path, locale, &requests[3..]);
        let text = answers[0]["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(is_turkish(text), turkish, "{language}: {text}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn diagnose_reports_the_capabilities_of_the_running_daemon() {
    use perdeon::ipc::{IpcRequest, IpcResponse};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let (dir, path, _svc) = config_with(COMMENTED);
    let socket = dir.path().join("daemon.sock");
    let mut caps = serde_json::to_value(perdeon::platform::runtime_capabilities()).unwrap();
    caps["desktop_environment"] = json!("the daemon's own session");
    let daemon_caps = caps.clone();
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let request: IpcRequest = serde_json::from_str(&line).unwrap();
            let answer = if request.method == "get_capabilities" {
                daemon_caps.clone()
            } else {
                json!({})
            };
            let reply = serde_json::to_string(&IpcResponse::ok(request.id, answer)).unwrap();
            let _ = stream.write_all(format!("{reply}\n").as_bytes()).await;
        }
    });

    let ctx = McpContext::new(path, Some(socket.display().to_string()));
    let report = call(&ctx, "diagnose", json!({})).await.unwrap();
    assert_eq!(report["daemon_reachable"], json!(true));
    assert_eq!(report["capabilities"], caps);

    let resource = handle_mcp_request(
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "resources/read",
            "params": { "uri": "perdeon://capabilities" }
        }),
        &ctx,
    )
    .await
    .unwrap();
    let text = resource["result"]["contents"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), caps);
}

// ---------------------------------------------------------------------------------------------
// Rollback, recovery and the write lock
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").is_ok_and(|meta| meta.uid() == 0)
}

fn copies(dir: &Path, kind: &str) -> Vec<String> {
    file_names(dir)
        .into_iter()
        .filter(|n| n.starts_with(&format!("config.toml.{kind}.")))
        .collect()
}

#[cfg(target_os = "linux")]
fn corrupt_copies(dir: &Path) -> Vec<String> {
    copies(dir, "corrupt")
}

/// What is replaced gets a file of its own. The backup stays the last good state, so repeating the
/// command does no harm and no moment exists in which only a temporary file holds it.
#[test]
fn a_rollback_keeps_later_edits_and_never_touches_the_backup() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    let (dir, path, svc) = config_with(original);
    let change = patch(json!({ "grace_ms": 9000 }));
    svc.apply_patch(&change, false, false).unwrap();
    // Edited by hand; repeating the last command changes nothing and refreshes no backup.
    let edited = format!("{}\n# mine\n[profiles.film]\nfit = \"fit\"\n", read(&path));
    fs::write(&path, &edited).unwrap();
    svc.apply_patch(&change, false, false).unwrap();
    let backup = config_backup_path(&path);
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&backup).unwrap());

    let first = svc.rollback_config().unwrap();
    assert!(first.changed);
    let kept = first.kept.unwrap();
    assert_eq!(read(&kept), edited);
    assert_eq!(read(&path), original);

    for _ in 0..2 {
        let again = svc.rollback_config().unwrap();
        assert!(!again.changed);
        assert_eq!(again.kept, None);
        assert_eq!(again.config.mirror.grace_ms, 7350);
    }
    assert_eq!(read(&path), original);
    assert_eq!(read(&backup), original);
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(&fs::metadata(&backup).unwrap()),
        inode,
        "the backup was written again"
    );

    // Rejected a second time within the same second: both states stay available.
    svc.apply_patch(&change, false, false).unwrap();
    let second = svc.rollback_config().unwrap().kept.unwrap();
    assert_ne!(second, kept);
    assert_eq!(read(&kept), edited);
    assert_eq!(copies(dir.path(), "before-rollback").len(), 2);
}

/// Two clicks on the button of the settings window.
#[test]
fn two_rollbacks_at_once_do_not_undo_each_other() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    for _ in 0..20 {
        let (dir, path, svc) = config_with(original);
        svc.apply_patch(&patch(json!({ "grace_ms": 9000 })), false, false)
            .unwrap();
        let clicks = [(); 2].map(|()| {
            let path = path.clone();
            thread::spawn(move || Config::rollback(&path).unwrap().changed)
        });
        let changed = clicks.map(|click| click.join().unwrap());
        assert_eq!(read(&path), original);
        assert_eq!(changed.iter().filter(|changed| **changed).count(), 1);
        assert_eq!(copies(dir.path(), "before-rollback").len(), 1);
    }
}

#[test]
fn recovery_after_a_rollback_does_not_bring_the_rejected_config_back() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    let (_dir, path, svc) = config_with(original);
    svc.apply_patch(&patch(json!({ "grace_ms": 9000 })), false, false)
        .unwrap();
    svc.rollback_config().unwrap();
    fs::write(&path, format!("{original}[ui]\ntray = flase\n")).unwrap();

    let report = Config::load_or_recover_corrupt(&path).unwrap().unwrap_err();
    assert_eq!(report.recovered_config.mirror.grace_ms, 7350);
    assert_eq!(read(&path), original);
}

#[test]
fn a_rollback_from_a_broken_file_keeps_that_file_and_the_good_backup() {
    let original = "[mirror]\ngrace_ms = 7350\n";
    // The second one is what an editor that does not write UTF-8 leaves behind.
    for broken in [&b"[mirror\n"[..], b"# \xfe\xf0\n[mirror]\ngrace_ms = 1\n"] {
        // The daemon does the same by itself when it starts.
        for (by_daemon, kind) in [(false, "before-rollback"), (true, "corrupt")] {
            let (dir, path, svc) = config_with(original);
            svc.apply_patch(&patch(json!({ "grace_ms": 9000 })), false, false)
                .unwrap();
            fs::write(&path, broken).unwrap();

            let kept = if by_daemon {
                let report = Config::load_or_recover_corrupt(&path).unwrap().unwrap_err();
                assert_eq!(report.recovered_config.mirror.grace_ms, 7350);
                report.backup_path
            } else {
                svc.rollback_config().unwrap().kept.unwrap()
            };
            assert_eq!(read(&path), original);
            assert_eq!(read(&config_backup_path(&path)), original);
            assert_eq!(fs::read(&kept).unwrap(), broken);
            let name = kept.file_name().unwrap().to_str().unwrap();
            assert_eq!(copies(dir.path(), kind), [name]);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_rollback_that_cannot_keep_the_current_file_is_refused() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    if is_root() {
        return; // root writes into read-only directories
    }
    let current = "# mine\n[mirror]\ngrace_ms = 9000\n";
    let (dir, real, _svc) = config_with(current);
    let sealed = dir.path().join("sealed");
    fs::create_dir(&sealed).unwrap();
    let path = sealed.join("config.toml");
    symlink(&real, &path).unwrap();
    fs::write(config_backup_path(&path), "[mirror]\ngrace_ms = 7350\n").unwrap();
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o555)).unwrap();

    let refused = ControlService::new(path).rollback_config();
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused.unwrap_err().code, ErrorCode::ConfigReadError);
    assert_eq!(read(&real), current);
}

/// A daemon that reads its config and then finds no display. With `full_disk` it cannot write more
/// than a few hundred bytes to any file.
#[cfg(target_os = "linux")]
fn start_without_display(config: &Path, full_disk: bool) -> std::process::Output {
    let home = config.parent().unwrap();
    let limit = if full_disk {
        "trap '' XFSZ; ulimit -f 1; "
    } else {
        ""
    };
    Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("{limit}exec \"$0\" \"$@\""))
        .arg(env!("CARGO_BIN_EXE_perdeon"))
        .args(["--json", "daemon", "--config"])
        .arg(config)
        .env_clear()
        .env("HOME", home)
        .env("PERDEON_STATE_DIR", home.join("state"))
        .env("XDG_RUNTIME_DIR", home)
        .env("WAYLAND_DISPLAY", "absent")
        .output()
        .unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_on_a_full_disk_never_leaves_the_user_without_a_config() {
    let good = format!("# {}\n[poster]\nfit = \"stretch\"\n", "x".repeat(4000));
    let (dir, path, _svc) = config_with("[general\n");
    fs::write(config_backup_path(&path), &good).unwrap();

    let out = start_without_display(&path, true);
    let log = String::from_utf8_lossy(&out.stderr);
    assert_eq!(read(&path), "[general\n", "{log}");
    assert_eq!(read(&config_backup_path(&path)), good);
    assert!(log.contains("Could not write the config file"), "{log}");

    // With space again the next start repairs it.
    start_without_display(&path, false);
    assert_eq!(read(&path), good);
    let copies = corrupt_copies(dir.path());
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(read(&dir.path().join(&copies[0])), "[general\n");
}

#[cfg(target_os = "linux")]
#[test]
fn a_missing_picture_does_not_keep_the_daemon_from_starting() {
    for key in ["background", "logo"] {
        let (_dir, path, _svc) = config_with(&format!("[poster]\n{key} = \"/nope/typo.png\"\n"));
        let out = start_without_display(&path, false);
        // It gets as far as the display server, which this test does not have.
        assert_eq!(out.status.code(), Some(5), "{key}: {out:?}");
    }
}

#[test]
fn a_stuck_writer_is_reported_instead_of_waited_for() {
    use fs4::fs_std::FileExt;
    let original = "[mirror]\ngrace_ms = 7350\n";
    let (dir, path, svc) = config_with(original);
    let lock_path = dir.path().join(".config.toml.lock");
    let lock = fs::File::create(&lock_path).unwrap();
    lock.lock_exclusive().unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let writer = {
        let svc = ControlService::new(path.clone());
        thread::spawn(move || {
            tx.send(svc.apply_patch(&patch(json!({ "grace_ms": 1 })), false, false))
                .unwrap()
        })
    };
    let answer = rx.recv_timeout(std::time::Duration::from_secs(12));
    FileExt::unlock(&lock).unwrap();
    writer.join().unwrap();
    let err = answer.expect("the writer must give up").unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message.contains(".config.toml.lock"), "{}", err.message);
    assert_eq!(read(&path), original);

    svc.apply_patch(&patch(json!({ "grace_ms": 1 })), false, false)
        .unwrap();
}

/// On a busy machine a queue of writers can take longer than the limit for a single one.
#[test]
fn writers_that_make_progress_are_waited_for() {
    use fs4::fs_std::FileExt;
    let (dir, path, svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    let lock = fs::File::create(dir.path().join(".config.toml.lock")).unwrap();
    lock.lock_exclusive().unwrap();

    let others = {
        let path = path.clone();
        thread::spawn(move || {
            for grace_ms in [1, 2, 3] {
                thread::sleep(std::time::Duration::from_secs(2));
                fs::write(&path, format!("[mirror]\ngrace_ms = {grace_ms}\n")).unwrap();
            }
            FileExt::unlock(&lock).unwrap();
        })
    };
    svc.apply_patch(&patch(json!({ "poll_ms": 900 })), false, false)
        .unwrap();
    others.join().unwrap();
    let cfg = Config::load(&path).unwrap();
    assert_eq!((cfg.mirror.grace_ms, cfg.general.poll_ms), (3, 900));
}

#[cfg(unix)]
#[test]
fn a_link_and_its_target_share_one_write_lock() {
    use fs4::fs_std::FileExt;
    let (dir, real, _svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    let config_dir = dir.path().join("home");
    fs::create_dir(&config_dir).unwrap();
    let link = config_dir.join("config.toml");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    // Held as a writer that was given the real path would hold it.
    let lock = fs::File::create(dir.path().join(".config.toml.lock")).unwrap();
    lock.lock_exclusive().unwrap();
    let through_link = ControlService::new(link);
    let change = patch(json!({ "grace_ms": 1 }));
    let err = through_link.apply_patch(&change, false, false).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    FileExt::unlock(&lock).unwrap();
    through_link.apply_patch(&change, false, false).unwrap();
}

/// `sudo perdeon config apply` used to create the lock file for root alone.
#[cfg(unix)]
#[test]
fn a_lock_file_that_cannot_be_written_still_locks() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, path, svc) = config_with("[mirror]\ngrace_ms = 7350\n");
    let lock = dir.path().join(".config.toml.lock");
    fs::write(&lock, "").unwrap();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();
    svc.apply_patch(&patch(json!({ "grace_ms": 1 })), false, false)
        .unwrap();
    assert_eq!(Config::load(&path).unwrap().mirror.grace_ms, 1);
}

// ---------------------------------------------------------------------------------------------
// Changes that must leave the rest alone
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn updating_a_profile_keeps_the_fields_that_were_not_given() {
    let (_dir, path, svc) = config_with(
        "[profiles.film]\ndescription = \"Movies\"\nbackground = \"/a.png\"\nlogo = \"/l.png\"\n\
         background_color = \"#102030\"\nfit = \"zoom\"\ndefault_mode = \"mirror\"\n",
    );
    let before = svc.list_profiles().unwrap()["film"].clone();
    let ctx = context(&path);
    call(&ctx, "set_profile", json!({ "name": "film", "fit": "fit" }))
        .await
        .unwrap();
    let mut expected = before.clone();
    expected.fit = Some(perdeon::config::FitMode::Fit);
    assert_eq!(svc.list_profiles().unwrap()["film"], expected);

    // `logo` and `clear_logo` contradict each other, so the newer one wins.
    let args = json!({ "name": "film", "clear_logo": true });
    call(&ctx, "set_profile", args).await.unwrap();
    let film = svc.list_profiles().unwrap()["film"].clone();
    assert_eq!((film.logo, film.clear_logo), (None, Some(true)));
    let args = json!({ "name": "film", "logo": "/new.png" });
    call(&ctx, "set_profile", args).await.unwrap();
    let film = svc.list_profiles().unwrap()["film"].clone();
    assert_eq!(film.logo.as_deref(), Some("/new.png"));
    assert_eq!(film.clear_logo, None);
    assert_eq!(film.background_color, before.background_color);
}

#[test]
fn switching_confinement_does_not_replace_the_pointer_policy() {
    use perdeon::config::PointerPolicy::{self, BlockPosterOutputs, Disabled, PrimaryOnly};
    let after = |jail: bool, policy: PointerPolicy, change: Value| {
        let mut cfg = Config::default();
        cfg.general.pointer_jail = jail;
        cfg.general.pointer_policy = policy;
        let next = apply_patch_to_config(&cfg, &patch(change)).unwrap();
        (next.general.pointer_jail, next.general.pointer_policy)
    };
    let on = || json!({ "general": { "pointer_jail": true } });
    let off = || json!({ "general": { "pointer_jail": false } });
    assert_eq!(after(false, PrimaryOnly, on()), (true, PrimaryOnly));
    assert_eq!(after(true, PrimaryOnly, on()), (true, PrimaryOnly));
    assert_eq!(after(false, Disabled, on()), (true, BlockPosterOutputs));
    // Off and on again must not lose the policy either.
    assert_eq!(after(true, PrimaryOnly, off()), (false, PrimaryOnly));
    let both = json!({ "general": { "pointer_jail": true, "pointer_policy": "primary_only" } });
    assert_eq!(after(false, Disabled, both), (true, PrimaryOnly));
    let refused = ConfigPatch::from_json_value(&json!({ "general": { "pointer_jail": "yes" } }));
    assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidArguments);
}

/// Versions before `pointer_guard` refuse a file that has it, so nobody gets it without choosing it.
#[test]
fn the_pointer_guard_appears_in_the_file_only_once_it_is_chosen() {
    use perdeon::config::PointerGuard;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[general]\npointer_jail = false\n").unwrap();
    let mut config = Config::load_or_default(&path).unwrap();
    assert_eq!(config.general.pointer_guard, PointerGuard::Auto);
    let text = config.render_for_path(&path).unwrap();
    assert!(!text.contains("pointer_guard"), "{text}");
    assert!(text.contains("pointer_jail = false"), "{text}");

    config.general.pointer_guard = PointerGuard::Strict;
    config.save(&path).unwrap();
    let mut config = Config::load_or_default(&path).unwrap();
    assert_eq!(config.general.pointer_guard, PointerGuard::Strict);
    assert!(!config.general.pointer_jail);

    config.general.pointer_guard = PointerGuard::Auto;
    let text = config.render_for_path(&path).unwrap();
    assert!(text.contains("pointer_guard = \"auto\""), "{text}");
}
