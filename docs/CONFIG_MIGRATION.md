# Configuration, Migration & Personal Data Isolation

Perdeon is a single general-purpose open-source product. Personal configs, corporate/institutional logos, posters, monitor profiles, hardware IDs, and local automation rules **always** live in platform-standard per-user directories — never in the repository.

## 1. Platform Standard Directories

| Platform | Configuration (`config.toml`) | Persistent State (`state.json`) | Local IPC Endpoint |
|---|---|---|---|
| **Linux** (XDG) | `$XDG_CONFIG_HOME/perdeon/config.toml` (`~/.config/perdeon/config.toml`) | `$XDG_STATE_HOME/perdeon/state.json` (`~/.local/state/perdeon/state.json`) | `$XDG_RUNTIME_DIR/perdeon.sock` (`0600`, fallback `$XDG_STATE_HOME/perdeon/perdeon.sock`) |
| **Windows 10/11** | `%APPDATA%\Perdeon\config.toml` | `%LOCALAPPDATA%\Perdeon\state\state.json` | `\\.\pipe\perdeon-control-<username>` (local-only; non-ASCII usernames get FNV-1a hex suffix) |
| **macOS 12+** | `~/Library/Application Support/Perdeon/config.toml` | `~/Library/Application Support/Perdeon/state/state.json` | `~/Library/Application Support/Perdeon/state/perdeon.sock` (`0600`) |

Use `perdeon --config /path/to/config.toml ...` to override the config path for one invocation.

To run an isolated instance next to an installed one, set `PERDEON_STATE_DIR` to a directory of its own. It moves the state, the instance lock and the IPC endpoint, and keeps the instance off D-Bus. Clients need the same variable. `PERDEON_IPC_ENDPOINT` alone moves only the endpoint: state and lock are still shared with the installed daemon.

## 2. Backward Compatibility with Legacy `v0.1` / `v0.2` Configs

Existing Linux/X11 `config.toml` files without `schema_version`, `protection_mode`, `pointer_policy`, `profiles`, or `triggers.rules` load with **zero breaking changes**:

- Missing `schema_version` defaults safely to `1`.
- Version 0.4 keeps schema 1. In `[poster]`, missing `video_speed`, `video_loop`, `video_muted` and
  `video_paused` mean `100`, `true`, `true` and `false` respectively. A different background resets
  pause and mute to their defaults. Use a preset ID such as `perdeon:cove` or `perdeon:dusk` instead of a
  path to keep a configuration portable. Older versions do not recognize those IDs.
- Release checks and downloads have separate opt-ins in `updates/preferences.json` next to the daemon state.
  Settings export, profile changes and MCP patches do not carry that consent.
- Missing `poster.protection_mode` defaults to `standard` (matching prior `ewmh-below` behavior).
- Missing `general.pointer_policy` respects existing `general.pointer_jail` (`true` -> `block_poster_outputs`, `false` -> `disabled`).
- Missing `general.pointer_guard` (macOS only) means `auto`: the strict guard stays in use where the Accessibility permission was already given, everyone else gets the standard one. The key is written only after it has been chosen, because versions before it refuse unknown keys.
- Missing `triggers.match_current_user_only` defaults to `true` (hardening multi-user safety automatically without breaking single-user workflows).
- Existing artwork paths (`~/Pictures/...`), `primary`, `poster_outputs`, `restore_mode`, `processes`, `grace_ms`, and user TOML comments are preserved untouched.

## 3. Safe, Idempotent Migration Workflow

Perdeon **never** automatically rewrites your production `config.toml` on startup or upgrade. When you want to explicitly upgrade an older config file to the latest schema metadata:

```bash
# 1. Always preview first (zero disk writes)
perdeon config migrate --dry-run

# 2. Apply migration (comment-preserving, atomic write, creates config.toml.bak)
perdeon config migrate

# 3. Verify everything validates cleanly
perdeon config validate
```

Running `perdeon config migrate` a second time is a safe no-op (`already_current: true`).

## 4. Atomic Saves, Rollback & Corrupt Config Recovery

- **Advisory locking + atomic rename:** Every `Config::save` / CLI / GUI / MCP write acquires a file lock (`.config.toml.lock` next to the real file, also when `config.toml` is a symlink), preserves comments via `toml_edit`, copies the prior valid config to `config.toml.bak`, writes a unique temporary sibling file, flushes with `sync_all()`, and atomically renames.
- **Your file stays yours:** A write touches only the lines it has to. Comments survive everywhere, including in and above `[profiles.*]` and `[[triggers.rules]]`; only the comments of a profile or list entry you remove go with it. Permissions are kept, also on the backup, and a symlinked `config.toml` (dotfile managers) stays a symlink while its target is updated.
- **Nothing to lose by repeating:** A change that is already in effect writes nothing, so the backup still holds the state before it. If the backup cannot be written, the change is refused.
- **No endless waiting:** If another program holds the lock for 5 seconds without saving anything, the write fails with `CONFLICT` and names the lock file.
- **No traces:** `--dry-run`, previews and read-only commands create no files. Temporary files of a writer that was killed are removed by the next write.
- **Instant rollback:** Restore the previous known-good configuration anytime:
  ```bash
  perdeon config rollback
  ```
  (Also available in the GUI **Profiles & Diff** tab and MCP `rollback` tool.) It goes back one write. The file it replaces is kept as `config.toml.before-rollback.<time>.<pid>`; to undo the rollback, copy it over `config.toml` and run `perdeon reload`. The backup stays as it is, so a second rollback changes nothing. If the copy cannot be written, nothing is rolled back.
- **Corrupt file quarantine:** If a manual edit introduces invalid TOML syntax, `Config::load_or_recover_corrupt` preserves the broken file at `config.toml.corrupt.<timestamp>`, attempts to restore `config.toml.bak` if valid, and never silently discards your edited file.

## 5. Keeping Personal Data Out of Git

- `.gitignore` excludes `config.toml`, `*.local.toml`, `state.json`, `*.corrupt.*`, `*.before-rollback.*`, previews, and credentials.
- `./scripts/privacy-scan.sh` runs both locally and in CI to prevent accidental commits of personal paths, machine names, organization branding, or credentials.
