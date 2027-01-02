# MCP Integration Guide (AI-Friendly Local Control)

Perdeon has **zero dependency on AI or cloud services** — every core feature works offline without an LLM. At the same time, Perdeon ships with an optional, local-only **Model Context Protocol (MCP)** server (`perdeon mcp`) so agents such as **Hermes Agent**, **Claude Desktop / Claude Code**, **OpenAI Codex CLI**, and any other standard MCP client can discover, validate, preview, and configure Perdeon cleanly without touching GUI controls or fragile shell scripts.

## 1. Security Boundaries & Protocol Compatibility

- **Local `stdio` transport only:** `perdeon mcp` reads newline-delimited JSON-RPC 2.0 from `stdin` and writes responses to `stdout`. It opens **zero network sockets** by default.
- **Strict JSON-RPC 2.0 & MCP negotiation:** Validates `"jsonrpc": "2.0"`, rejects batch arrays and malformed envelopes with `-32600`, rejects unknown tools and malformed `tools/call` parameters with `-32602`, and negotiates protocol revisions `2024-11-05`, `2025-03-26`, and `2025-06-18` (emitting `structuredContent` only on negotiated `>= 2025-06-18` non-error tool responses).
- **Strict arguments:** Every call is checked against the tool's advertised `inputSchema`. A wrong type or an unknown name is refused with `INVALID_ARGUMENTS` and changes nothing.
- **Structured tool errors:** A tool that refuses its input answers with `isError: true` and a JSON body such as `{"code": "CONFIG_VALIDATION_ERROR", "message": "..."}`. Codes match the CLI (`INVALID_ARGUMENTS`, `CONFIG_VALIDATION_ERROR`, `BACKUP_NOT_FOUND`, `DAEMON_NOT_RUNNING`, ...).
- **Strictly scoped surface:** Exposes **only** Perdeon's 26 typed domain tools and 3 read-only resources (plus `resources/templates/list`) backed by the exact same `ControlService` and local IPC client as the CLI and GUI.
- **No arbitrary escape:** Zero shell command execution tools, zero arbitrary filesystem read/write tools, and zero bypass of user privacy or `automation_policy` settings.
- **Non-destructive partial updates:** Modifying a single setting uses `Config::update_atomic` (exclusive lock across read-modify-write), preserves all unrelated user settings and profiles, keeps TOML comments, file permissions and symlinks, and creates an automatic `.bak` backup for one-call `rollback`. If the backup cannot be written, neither is the change.
- **Honest reload result:** After a write, `daemon_reloaded: true` means the running daemon uses the new settings; if the screens could not follow them, `reload_warning` gives the reason. `false` with a `reload_error` means the daemon refused them or did not answer. `false` with `reload_error: null` means no daemon is running (or `reload: false` was requested) and only the file changed.

## 2. Client Setup Snippets & Reusable Agent Skill

Perdeon ships a general-purpose, platform-neutral Agent Skill at [`skills/perdeon/SKILL.md`](../skills/perdeon/SKILL.md) compatible with Hermes Agent, Claude Code, Codex CLI, and any Agent Skills-compatible client. It teaches agents to inspect `get_config` and `get_capabilities` first, preview diffs (`--dry-run` / `preview_config_changes`), mutate only requested fields, and fall back seamlessly to the `--json` CLI whenever MCP is not configured.

### Hermes Agent (CLI or `~/.hermes/config.yaml`)

Register and verify directly with the Hermes CLI:

```bash
hermes mcp add perdeon --command perdeon --args mcp
hermes mcp test perdeon
```

`hermes mcp add` lists the tools it found and asks `Enable all 26 tools? [Y/n/select]`. Answer `Y`; without a terminal it cancels and saves nothing. Hermes shows 28 tools, because it adds `list_resources` and `read_resource`.

Or add to `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  perdeon:
    command: "perdeon"
    args: ["mcp"]
    # Optional: override config path
    # args: ["--config", "/path/to/config.toml", "mcp"]
    # Recommended on Linux: Hermes withholds the session variables. Without them, and with
    # the daemon stopped, `list_displays` fails and `get_capabilities` says "headless".
    # env:
    #   DISPLAY: ${DISPLAY}                 # X11
    #   WAYLAND_DISPLAY: ${WAYLAND_DISPLAY} # Wayland
```

Hermes behaviour worth knowing (observed with 0.23.3):

- **Three failed calls in a row pause every Perdeon tool for about a minute.** Any successful call resets the count. If the daemon may be stopped, call `get_config` or `diagnose` after a `DAEMON_NOT_RUNNING` answer instead of repeating `get_status`.
- **Keep Tool Search on** (`tools.tool_search.enabled`, the default). With it off, Hermes replaces a tool name the model invented with the closest real one and runs that: in our run `mcp__perdeon__format_disk` executed `reload`. With Tool Search on, the same call is rejected.
- **A call interrupted by a server crash is not repeated.** Hermes reports that the operation may have completed and starts a new server for the next call. Read `get_config` before trying again.

### Claude Desktop / Claude Code (`claude_desktop_config.json` or `.mcp.json`)

```json
{
  "mcpServers": {
    "perdeon": {
      "command": "perdeon",
      "args": ["mcp"]
    }
  }
}
```

### OpenAI Codex CLI (`~/.codex/config.toml`)

```toml
[mcp_servers.perdeon]
command = "perdeon"
args = ["mcp"]
```

## 3. Available MCP Tools (26)

| Category | Tool | Mutates State? | Description |
|---|---|---|---|
| **Inspect** | `get_status` | No | Live daemon mode, control ownership, pending mirror confirmation, active triggers, pointer jail, poster outputs |
| **Inspect** | `list_displays` | No | Connected displays, resolutions, refresh rates, geometry, primary/rotation |
| **Inspect** | `get_capabilities` | No | Runtime OS/display-server capability matrix (`supported`/`degraded`/`permission_required`/`unsupported`) & OS permissions |
| **Inspect** | `diagnose` | No | Structured health diagnostics across config, state snapshot, IPC, and platform |
| **Config** | `get_config` | No | Current effective configuration as JSON |
| **Config** | `get_config_schema` | No | JSON Schema (Draft 2020-12) describing every config field, default, and range |
| **Config** | `validate_config` | No | Validate current config schema and referenced background/logo files |
| **Config** | `preview_config_changes` | No | Dry-run a partial `ConfigPatch` (supports nested canonical sections or flat patch keys; unknown fields rejected) |
| **Config** | `apply_config` | Config (+ reload) | Atomically apply a partial `ConfigPatch` (supports `dry_run: true`) while preserving comments & `.bak` |
| **Config** | `rollback` | Config (+ reload) | Put the `.bak` backup of the last write back (one step; a second call changes nothing) and reload running daemon. The replaced file is kept and named in `replaced_config_path` |
| **Live Mode** | `set_mode` | Live display | Switch daemon mode (`auto`, `poster`, `mirror`) |
| **Live Mode** | `toggle` | Live display | Toggle Poster <-> Mirror (enters manual hold) |
| **Live Mode** | `reload` | Live daemon | Live-reload `config.toml` and poster assets in the running daemon. `warning` says why the screens could not follow |
| **Live Mode** | `confirm_mirror` | Live display | Approve a pending mirror confirmation under `triggers.policy = "confirm"` while keeping `Auto` mode |
| **Session** | `session_start` | Live display | Signal an external session start trigger |
| **Session** | `session_end` | Live display | Signal an external session end trigger |
| **Poster** | `set_poster` | Config (+ reload) | Update outputs, background (including preset IDs and local video), logo, position, width, color, fit, protection, `evacuate_windows`, `video_speed` (25–200), `video_loop`, `video_muted`, `video_paused` (`dry_run` supported) |
| **Pointer** | `set_pointer_policy` | Config (+ reload) | Update pointer confinement policy (`block_poster_outputs`, `primary_only`, `disabled`) |
| **Triggers** | `set_automation_policy` | Config (+ reload) | Update automation policy (`auto`, `confirm`, `disabled`), `grace_ms`, `poll_ms`, `session_timeout_min`, `match_current_user_only` |
| **Triggers** | `list_triggers` | No | List watched processes, automation policy, poll interval, and structured rules |
| **Triggers** | `add_trigger` | Config (+ reload) | Add a watched process trigger and optional `grace_ms` delay (`dry_run` supported) |
| **Triggers** | `remove_trigger` | Config (+ reload) | Remove a watched process trigger (`dry_run` supported) |
| **Profiles** | `list_profiles` | No | List saved named profiles |
| **Profiles** | `set_profile` | Config | Create a named profile or update the given fields of an existing one (`description`, `background`, `fit`, `protection_mode`, `pointer_policy`; `dry_run` supported) |
| **Profiles** | `remove_profile` | Config | Delete a named profile without touching other settings (`dry_run` supported) |
| **Profiles** | `apply_profile` | Config (+ reload) | Apply a named profile onto active config (`dry_run` supported) |

## 4. Read-Only MCP Resources (3)

- `perdeon://status` (`application/json`) — Live daemon status JSON (returns JSON-RPC `-32603` when daemon is offline)
- `perdeon://capabilities` (`application/json`) — Runtime platform capabilities JSON
- `perdeon://config/schema` (`application/schema+json`) — Full JSON Schema (Draft 2020-12)

## 5. End-to-End Agent Walkthrough

**User instruction to Hermes Agent / Claude:**
> *"Make the second monitor a poster screen with `~/Pictures/welcome.png`, mirror when Remmina opens, and return to poster mode 3 seconds after it closes."*

**Deterministic MCP tool sequence executed by the agent:**
1. `list_displays` -> identifies primary display (`DP-1`) and secondary display (`HDMI-1`).
2. `get_capabilities` -> confirms `poster_surface` and `mirroring` are supported on this session.
3. `set_poster` with `{ "poster_outputs": ["HDMI-1"], "background": "~/Pictures/welcome.png", "dry_run": true }` -> verifies exact diff before writing.
4. `set_poster` with `{ "poster_outputs": ["HDMI-1"], "background": "~/Pictures/welcome.png", "dry_run": false }` -> saves atomically with `.bak` backup and reloads daemon.
5. `add_trigger` with `{ "process": "remmina", "grace_ms": 3000 }` -> adds trigger and sets `mirror.grace_ms = 3000`, reloading daemon.
6. `validate_config` + `get_status` -> confirms valid config, active `poster` mode, and `auto = true`.

This sequence makes two writes, so one `rollback` undoes only step 5. To undo everything with one call, send all fields in a single `apply_config` patch.

## 6. Verified with Hermes Agent

`scripts/qa-hermes/run.sh` runs the real Hermes Agent against the real `perdeon` binary in a sandbox with no network, a fresh `HERMES_HOME`, and a temporary config:

```bash
cargo build --release
scripts/qa-hermes/run.sh --perdeon target/release/perdeon --out hermes-report.json
```

It needs Linux, `python3`, `bubblewrap`, `Xvfb`, and a source-checkout install of Hermes. It is skipped with a message when one of them is missing. It prints a JSON report with the evidence for each check.

| Part | In this run |
|---|---|
| Hermes CLI, agent loop, MCP client, tool dispatcher | Real (0.23.3) |
| `perdeon mcp`, daemon, CLI, config file, IPC | Real |
| Language model | **Not real.** A scripted local server picks each call from the tool results Hermes sends it |
| Display | **Virtual.** One Xvfb screen: no monitor, poster window, or pointer confinement is exercised |

Confirmed with Hermes 0.23.3 and Perdeon 0.3.0:

- `hermes chat` discovers the tools, reads the config, previews a change, applies it, reads it back, and rolls it back. The CLI and the file show the same values at each step, and after `rollback` the file is byte-identical to the original.
- Invalid patches, missing arguments, and unknown tools reach Hermes as errors and leave the file unchanged.
- `set_mode`, reload after a change, and reload after a rollback take effect in a live daemon. If the change names a background file that does not exist, it is reported in `reload_error`, and the daemon keeps running.
- Killing the server during a call gives Hermes an error and leaves the config intact. Across 100 kills spread over a write (sent by a plain MCP client), the file was always one complete version.
- Hermes and the CLI writing at the same time lose nothing, whether they change different fields or add triggers to the same list, and a reader never sees a partial file.

## 7. Good to know

- **Arguments are checked against the tool's schema before anything happens.** A `dry_run` that is a string or a number, a misspelled argument, a `null` where the schema does not list it, or a missing `patch` is answered with `INVALID_ARGUMENTS`, and nothing is written.
- **`rollback` goes back one write.** Repeating an `apply_config` that already succeeded writes nothing and keeps the backup, so it is safe after a lost answer. Of two different writes, only the second can be undone.
- **`add_trigger` adds, `triggers_processes` replaces.** Any number of clients can call `add_trigger` and `perdeon trigger add` at the same time. A patch with `triggers_processes` sets the whole list.
- **`"logo": null` removes the logo**, like `set_poster` with `clear_logo: true`. `"evacuate_windows": null` returns to the default of the protection mode.
- **`get_capabilities` and `diagnose` ask the running daemon.** Only when no daemon answers do they describe the MCP server's own session, which is `headless` unless the client passes on `DISPLAY` or `WAYLAND_DISPLAY`.
- **Messages follow `ui.language`** (`en`, `tr`, or `auto` for the locale) where they describe the configuration. Error codes never change with the language, and messages about tool arguments are always in English.
