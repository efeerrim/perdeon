---
name: perdeon
description: "Manage multi-display curtains, mirroring, and automation."
version: 0.4.0-beta.1
author: Perdeon Contributors
license: GPL-3.0-or-later
platforms: [linux, macos, windows]
metadata:
  hermes:
    tags: [displays, multi-monitor, poster, mirroring, automation, mcp]
    related_skills: []
---

# Perdeon Skill

Perdeon (*Your displays, your rules.*) is an offline-first, cross-platform Rust utility for secondary display poster curtains, dynamic mirroring, pointer confinement, and application/session/schedule automation across Linux (X11 & Wayland), Windows 10/11, and macOS 12+.

Every operation is available over **both** the programmatic `--json` CLI and the optional local `stdio` MCP server (`perdeon mcp`). MCP is never required; both surfaces share the exact same atomic Control API and local IPC protocol.

## When to Use

- Configure secondary monitors as poster/signage/privacy curtains (`standard` or `strict` protection mode).
- Set up automatic display mirroring when specific apps open (e.g. remote desktop, presentation, or media apps) and return to poster mode after a grace delay.
- Configure pointer confinement (`block_poster_outputs`, `primary_only`, `disabled`), named display profiles, or automation policies (`auto`, `confirm`, `disabled`).
- Discover connected monitors, query honest runtime platform capabilities and OS permissions, or diagnose/roll back display and configuration issues.
- **Don't use for:** Remote desktop streaming, modifying system-wide `/etc` or root services, or bypassing Wayland/macOS OS security restrictions.

## Non-Negotiable Safety Rules

1. **Read current state before mutating:** Always inspect `get_config` (`perdeon --json config get`), `list_displays` (`perdeon --json displays`), and `get_capabilities` (`perdeon --json capabilities`) before changing any setting.
2. **Preview diffs first:** Run `preview_config_changes` (or `--dry-run`) before writing to disk so you can verify only the user-requested fields change.
3. **Mutate only requested fields:** Never overwrite `config.toml` from scratch. Use Perdeon's partial patch tools/commands — they acquire an exclusive advisory lock, preserve unrelated settings and profiles, and keep a `.bak` backup of the last write. `rollback` goes back exactly one write, so put related fields in one patch. What it replaces, including later edits by the user, is kept in the file named by `replaced_config_path`. A second `rollback` changes nothing and answers `rolled_back: false`. Repeating an apply that already succeeded writes nothing and keeps the backup.
4. **Respect OS capability truth:** If `get_capabilities` reports `unsupported` (e.g. global pointer confinement on Wayland) or `permission_required`, report it honestly and guide the user rather than hacking around OS security boundaries. The exception is `display_server: headless` on a desktop: the MCP client did not pass on `DISPLAY` / `WAYLAND_DISPLAY`, so start the daemon or forward them in the client's `env` before you conclude anything.

## Prerequisites & Optional Setup

- **CLI only (zero MCP setup needed):** Ensure `perdeon` is on `PATH` (check with `perdeon --version`).
- **User autostart installation (never overwrites existing `config.toml`):**
  ```bash
  perdeon install-user --dry-run
  perdeon install-user
  ```
- **Optional local stdio MCP server** (zero network sockets, zero arbitrary shell/filesystem tools):
  - **Hermes Agent:**
    ```bash
    hermes mcp add perdeon --command perdeon --args mcp   # answer Y to "Enable all 26 tools?"
    hermes mcp test perdeon
    ```
  - **Claude Desktop / Claude Code (`claude_desktop_config.json` / `.mcp.json`):**
    ```json
    { "mcpServers": { "perdeon": { "command": "perdeon", "args": ["mcp"] } } }
    ```
  - **Codex CLI (`~/.codex/config.toml`):**
    ```toml
    [mcp_servers.perdeon]
    command = "perdeon"
    args = ["mcp"]
    ```

## Command & MCP Parity Reference

Use MCP tools when Perdeon's MCP server is registered, or the equivalent `--json` CLI command anywhere a terminal is available:

| Task | MCP Tool (`perdeon mcp`) | CLI Equivalent (`--json` supported) |
|---|---|---|
| Inspect live status | `get_status` | `perdeon --json status` |
| List displays & geometry | `list_displays` | `perdeon --json displays` |
| Query OS capabilities & permissions | `get_capabilities` | `perdeon --json capabilities` |
| Read current config | `get_config` | `perdeon --json config get` |
| Read Draft 2020-12 JSON Schema | `get_config_schema` | `perdeon --json config schema` |
| Validate config & image files | `validate_config` | `perdeon --json config validate` |
| Preview partial config diff | `preview_config_changes` | `perdeon --json config diff --patch-json '<JSON>'` |
| Apply partial config patch | `apply_config` | `perdeon --json config apply --patch-json '<JSON>'` |
| Roll back to `.bak` backup | `rollback` | `perdeon --json config rollback` |
| Migrate legacy config safely | *(CLI only)* | `perdeon --json config migrate --dry-run` / `migrate` |
| Switch live mode | `set_mode` | `perdeon --json mode <auto\|poster\|mirror>` |
| Toggle Poster <-> Mirror | `toggle` | `perdeon --json toggle` |
| Approve pending confirm mirror | `confirm_mirror` | `perdeon --json confirm` |
| Live-reload running daemon | `reload` | `perdeon --json reload` |
| Signal external session | `session_start` / `session_end` | `perdeon --json session <start\|end>` |
| Configure poster & protection | `set_poster` | `perdeon --json poster set --outputs ... --background ... --protection-mode <standard\|strict> [--evacuate-windows true\|false] [--dry-run]` |
| Play or pause a video | `set_poster` | `perdeon --json poster set --background perdeon:aurora --video-paused false --video-speed 100 --video-loop true --video-muted true` |
| Configure pointer policy | `set_pointer_policy` | `perdeon --json pointer set <block_poster_outputs\|primary_only\|disabled> [--dry-run]` |
| List/add/remove triggers | `list_triggers`, `add_trigger`, `remove_trigger` | `perdeon --json trigger <list\|add\|remove> ...` |
| Configure automation policy | `set_automation_policy` | `perdeon --json trigger policy --policy <auto\|confirm\|disabled> --grace-ms N --poll-ms N` |
| Manage named profiles | `list_profiles`, `set_profile`, `remove_profile`, `apply_profile` | `perdeon --json profile <list\|set\|remove\|apply> ...` |
| Run full local diagnostics | `diagnose` | `perdeon --json diagnose` |
| Stream live events / Stop daemon | *(CLI only)* | `perdeon --json events --count 5` / `perdeon --json quit` |

## Standard Safe Procedure

Follow these exact steps whenever a user asks to change Perdeon's display or automation configuration:

1. **Discover environment & existing config:**
   - Run `get_capabilities`, `list_displays`, and `get_config` (or `perdeon --json capabilities`, `perdeon --json displays`, `perdeon --json config get`).
   - *Done when:* You know exact connector names (e.g. `HDMI-1`, `DISPLAY2`, `Display-2`), which capabilities are `supported` vs `unsupported`/`permission_required`, and every existing setting you must preserve.
2. **Preview targeted changes (dry-run):**
   - Call the narrow domain tool with `"dry_run": true` (e.g. `set_poster`, `add_trigger`, `set_pointer_policy`, `set_automation_policy`, or `preview_config_changes`), or pass `--dry-run` on CLI.
   - Send `dry_run` as a JSON boolean. Anything else is refused with `INVALID_ARGUMENTS` and writes nothing.
   - *Done when:* The returned diff touches ONLY the fields requested by the user and leaves existing profiles, triggers, and artwork untouched.
3. **Apply atomically & reload:**
   - Re-run with `"dry_run": false` (or omit `--dry-run`). Perdeon writes atomically via `.bak` backup and live-reloads the running daemon.
   - Read `daemon_reloaded` in the response. `false` with a `reload_error` means the daemon refused the settings or did not answer; `false` without one means no daemon is running and only the file changed. `true` with a `reload_warning` means the settings are in effect, but the screens could not follow them. Tell the user which one it is rather than claiming live reload succeeded.
   - *Done when:* `ok == true` (CLI) or `isError == false` (MCP), and `report.changes` lists every requested field. An empty list means the settings already had these values.
4. **Verify final state:**
   - Run `validate_config` + `get_status` (or `perdeon --json config validate` + `perdeon --json status`).
   - *Done when:* `valid == true` and live mode/triggers/poster outputs match the user's goal.

## Troubleshooting & Pitfalls

- **Exit codes (`--json` `error.code`):**
  - `2` (`INVALID_ARGUMENTS`): Unknown argument or patch key, wrong value type, or invalid enum value. Nothing was written; check `config schema`.
  - `3` (`CONFIG_PARSE_ERROR` / `CONFIG_VALIDATION_ERROR`): Broken TOML or missing poster/logo path; run `perdeon --json config validate` or recover with `perdeon --json config rollback`.
  - `4` (`DAEMON_NOT_RUNNING`): Daemon is not running; start with `perdeon daemon` or OS autostart (`systemctl --user start perdeon.service`, LaunchAgent, or `perdeonw.exe daemon`).
  - `6` (`UNSUPPORTED_CAPABILITY`): Genuine OS/compositor limitation (for example Sway mirroring, Wayland global pointer confinement, or GNOME Wayland posters without the optional `perdeon-curtain@perdeon.dev` extension).
  - `7` (`PERMISSION_REQUIRED`): An operating system permission is missing. On macOS only the optional strict pointer guard (`perdeon pointer guard strict`) uses one (Accessibility); without it the standard guard works.
  - Config writes exit `0` even when the daemon is stopped; only live commands (`status`, `mode`, `reload`, ...) return `4`.
- **Patch field names:** Flat keys (`{"language": "en"}`) and TOML sections (`{"ui": {"language": "en"}}`) both work. `poll_ms` is the general interval, `triggers_poll_ms` the one for triggers. `"logo": null` removes the logo, like `set_poster` with `clear_logo: true`. `triggers_processes` replaces the whole list; use `add_trigger` to add one.
- **Hermes Agent pauses all Perdeon tools for about a minute after three failed calls in a row.** After an error, make a successful read (`get_config`, `diagnose`) before the next attempt. If a call was interrupted, read `get_config` first: it may have been applied.
- **Confirm policy (`triggers.policy = "confirm"`):** When a trigger fires, Perdeon stays in Poster mode and sets `pending_mirror_confirmation = true`. Approve it with `confirm_mirror` / `perdeon confirm` (keeps `Auto` mode so trigger exit returns to Poster automatically).
- **Emergency recovery:** Always safe to run `perdeon --json diagnose` first, and `perdeon --json config rollback` if a recent edit caused an issue.
