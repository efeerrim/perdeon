# CLI Reference

Perdeon's CLI is a first-class automation and scripting interface. Every subcommand is non-interactive by default, supports human-readable output as well as `--json` versioned machine output, and shares the exact same `ControlService` and IPC protocol as the GUI and MCP server.

Running `perdeon` with no subcommand (or launching `perdeonw.exe` on Windows / `Perdeon.app` on macOS) opens the Settings GUI when compiled with the `gui` feature, or prints CLI help on headless builds.

## 1. Global Flags

| Flag | Description |
|---|---|
| `--json` | Emit versioned JSON envelope (`{"api_version": "1.0", "ok": true\|false, "data": ..., "error": ...}`) |
| `--config <PATH>` | Override `config.toml` path for subcommands (`daemon`, `config`, `poster`, `pointer`, `trigger`, `profile`, `settings`, `mcp`, `install-user`, `diagnose`) |
| `--version` / `-V` | Print Perdeon version |
| `--help` / `-h` | Print help |

## 2. Exit Codes & Structured Error Codes

Error codes in JSON are strictly language-independent (`SCREAMING_SNAKE_CASE`) and stable across locales:

| Exit Code | `ErrorCode` | Meaning |
|---|---|---|
| `0` | — | Success |
| `1` | `INTERNAL_ERROR` | Unexpected internal error, or a running daemon that does not answer or end in time |
| `2` | `INVALID_ARGUMENTS` | Invalid CLI argument, enum value, or unknown JSON patch field |
| `3` | `CONFIG_READ_ERROR` / `CONFIG_PARSE_ERROR` / `CONFIG_VALIDATION_ERROR` | Config unreadable, malformed TOML, or failed schema/asset validation |
| `4` | `DAEMON_NOT_RUNNING` | Daemon is not running or IPC endpoint unreachable |
| `5` | `DISPLAY_BACKEND_ERROR` | OS display server / compositor rejected operation |
| `6` | `UNSUPPORTED_CAPABILITY` | Feature is genuinely unsupported on this OS/compositor, for example mirroring on Sway or a poster on GNOME without the extension |
| `7` | `PERMISSION_REQUIRED` | OS permission required (e.g. macOS Accessibility) |
| `8` | `NOT_FOUND` / `BACKUP_NOT_FOUND` | Requested profile/trigger or `.bak` backup file does not exist |
| `9` | `CONFLICT` | Concurrent write or state conflict, a config lock held by a stuck program, or a second daemon for the same state directory or endpoint |

If a change was saved but the running daemon refuses it or does not answer, the command fails with the daemon's own code. The JSON then has `"ok": false` and the reason in `reload_error`; the change stays in the file. If the daemon uses the change but the screens could not follow it, the command succeeds and `reload_warning` gives the reason. `quit --json` answers with `"stopped": true` once the process has ended, and fails with `INTERNAL_ERROR` if it is still there after 15 s. `config rollback --json` names the kept file in `replaced_config_path`; `"rolled_back": false` means the config already was the backup.

## 3. Command Reference

### Inspection & Live State

```bash
perdeon status [--json]              # Active mode, control ownership, pending confirmation, jail, triggers, poster outputs
perdeon displays [--name NAME] [--json]  # Connected displays, modes, geometry, rotation (alias: monitors)
perdeon capabilities [--json]        # Runtime OS/compositor capability matrix & permission statuses
perdeon diagnose [--json]            # Structured health report (config, state, IPC, capabilities)
perdeon events [--count N] [--json]  # Stream live daemon events (`mode_changed`, `config_reloaded`, `display_changed`)
```

### Live Mode & Daemon Control

```bash
perdeon daemon [--config PATH] [--no-jail] [--ipc ENDPOINT] [--log-level info]
perdeon mode <auto|poster|mirror>    # Switch mode (switches to manual unless `auto`)
perdeon toggle                       # Toggle between Poster and Mirror (manual hold)
perdeon confirm                      # Approve pending mirror confirmation (under policy = confirm) while keeping Auto mode
perdeon reload                       # Live-reload config.toml in the running daemon
perdeon quit                         # Restore displays, end the daemon and wait for it (up to 15 s)
perdeon session <start|end>          # External automation hook (e.g. presentation/kiosk script)
perdeon [--config PATH] settings     # Launch Settings GUI (when built with `gui` feature)
perdeon [--config PATH] mcp          # Run local stdio MCP server
```

### Programmatic Configuration (Atomic, Comment-Preserving)

Every mutating command supports `--dry-run` (computes diff without writing disk!) and preserves existing TOML comments and unrelated user settings:

```bash
# Poster visuals & protection
perdeon poster set \
  --outputs HDMI-1 \
  --background ~/Pictures/welcome.png \
  --logo ~/Pictures/logo.png \
  --logo-position top-right \
  --logo-width 20% \
  --background-color "#101014" \
  --fit zoom \
  --protection-mode strict \
  --evacuate-windows true \
  [--dry-run] [--reload true|false] [--json]

# Still and moving posters. Select a new file to reset pause and start muted.
perdeon poster set --background perdeon:aurora --video-speed 75 --video-loop true
perdeon poster set --background ~/Videos/welcome.mp4 --video-muted true
perdeon poster set --video-paused true
perdeon poster set --video-paused false --video-speed 125
# There are seven IDs after perdeon: tide, cove, silk, atrium, oled, aurora, dusk.
# Use 25 through 200 for speed. The default is 100. Files loop by default.

# Pointer confinement policy (positional argument)
perdeon pointer set <block_poster_outputs|primary_only|disabled> [--dry-run] [--reload true|false] [--json]
perdeon pointer guard <auto|standard|strict> [--dry-run] [--reload true|false] [--json]   # macOS; only strict needs a permission

# Automation triggers, grace period & policy
perdeon trigger list [--json]
perdeon trigger add remmina --grace-ms 3000 [--dry-run] [--reload true|false] [--json]
perdeon trigger remove remmina [--dry-run] [--reload true|false] [--json]
perdeon trigger policy \
  --policy <auto|confirm|disabled> \
  --grace-ms 2000 \
  --poll-ms 500 \
  --session-timeout-min 0 \
  --match-current-user-only true \
  [--dry-run] [--reload true|false] [--json]

# Named profiles
perdeon profile list [--json]
perdeon profile set presentation --background ~/Pictures/slides.png --protection-mode strict [--dry-run] [--json]
perdeon profile apply presentation [--dry-run] [--reload true|false] [--json]
perdeon profile remove presentation [--dry-run] [--json]

# Schema, validation, diff, patch, migration & rollback
perdeon config schema [--json]                             # Machine-readable JSON Schema (Draft 2020-12)
perdeon config get [--json]                                # Current effective config as JSON
perdeon config validate [--schema-only] [--json]           # Validate schema + referenced artwork files
perdeon config diff --patch-json '{"mirror":{"grace_ms":3000}}' [--json]
perdeon config apply --patch-json '{"mirror":{"grace_ms":3000}}' [--dry-run] [--reload true|false] [--json]
perdeon config migrate [--dry-run] [--json]                # Idempotent schema migration (creates .bak)
perdeon config rollback [--reload true|false] [--json]     # Go back one write (config.toml.bak); the replaced file is kept
```

## 4. Example — Full Automated Setup Without GUI

> *"Make the second monitor a poster screen with this background image, mirror when Remmina opens, and return to poster mode 3 seconds after it closes."*

```bash
# 1. Inspect connected displays
perdeon --json displays

# 2. Configure poster output and background (preview first, then apply)
perdeon --json poster set --outputs HDMI-1 --background ~/Pictures/poster.png --dry-run
perdeon --json poster set --outputs HDMI-1 --background ~/Pictures/poster.png

# 3. Add Remmina trigger with 3000 ms return-to-poster grace period
perdeon --json trigger add remmina --grace-ms 3000

# 4. Validate and reload running daemon
perdeon --json config validate
perdeon --json reload
```
