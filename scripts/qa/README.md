# perdeon-qa: the test-kit harness

`perdeon-qa` checks a perdeon binary on a real computer without putting that computer at risk. One Rust program (`crates/perdeon-qa`) serves Linux, macOS and Windows. It is test tooling only and is never part of a perdeon release.

It treats perdeon as a black box: it starts the binary as a subprocess and reads its command-line output. Whether the displays are back to normal is decided by the independent rescue tool in [`scripts/rescue`](../rescue), which uses only operating-system mechanisms and never calls perdeon.

## Stages

| Stage | What it does | Changes the layout |
|---|---|---|
| `readonly` | Version, schema, capabilities, displays, diagnostics, poster preview, config round trip with byte-exact rollback, MCP contract, Unicode paths | No |
| `layout` | Poster, mirroring, clean quit, crash drill, rescue drill | Yes, for a few seconds at a time |
| `pointer` | Pointer confinement for 10 seconds, then automatic release | Poster only |

```bash
cargo build --release -p perdeon -p perdeon-qa

target/release/perdeon-qa readonly --perdeon target/release/perdeon
target/release/perdeon-qa layout   --perdeon target/release/perdeon --rescue scripts/rescue/perdeon-rescue.sh
target/release/perdeon-qa pointer  --perdeon target/release/perdeon --rescue scripts/rescue/perdeon-rescue.sh
```

On Windows, use the `.exe` files and `scripts\rescue\perdeon-rescue.ps1`.

| Option | Meaning |
|---|---|
| `--out FILE` | Report path. Default: `raporlar/` inside a test kit, otherwise the current directory |
| `--lang tr\|en` | Console language, Turkish by default |
| `--timeout SECS` | Watchdog limit, 120 to 7200, default 900 |
| `--yes-change-layout` | Consent without typing the confirmation word |
| `--non-interactive` | No questions, one-second holds. Needs `--yes-change-layout` |

| Exit code | Meaning |
|---|---|
| 0 | Every check passed or was skipped |
| 1 | At least one check failed |
| 2 | Usage error |
| 3 | A safety precondition was not met, nothing was changed |

## Safety model

`layout` and `pointer` run in this order and stop at the first step that fails:

1. The displays must be readable and not mirrored already.
2. No other perdeon process of any user and no live perdeon control endpoint may exist. This is checked again right before the first change.
3. The user types the confirmation word.
4. The rescue tool takes a native snapshot, and an immediate comparison must match it.
5. The rescue tool's watchdog is armed in a process of its own, outside the terminal.

Only then does the stage start an isolated daemon with a private config, state directory and control endpoint, and a generated poster that says PERDEON TEST. Every change has a countdown and returns by itself.

| If this happens | The layout is restored by |
|---|---|
| A check fails, Ctrl+C, terminal closed, panic | `perdeon-qa`, through the rescue tool |
| `perdeon-qa` is killed or hangs past the timeout | The watchdog |
| Everything above fails | The user, with `0-KURTARMA` from the kit |

On Linux the harness gives perdeon's control commands a dead D-Bus address, because perdeon falls back to the session bus and could otherwise reach a different daemon.

## Report

JSON with `qa_schema_version` 2.0: system, stage, checks, safety record and summary. Home directory, user name, host name, temporary paths, monitor names, device paths and UUIDs are removed from every text; displays appear as `display-1`, `display-2`. The user's own `config.toml` is compared by fingerprint in the `readonly` stage and never printed.

- `safety.final_native_layout_ok` is the verdict of the rescue tool, not of perdeon.
- Checks ending in `_honest` pass when perdeon admits that something is unsupported, and fail when it reports success or a misleading reason.
- Checks starting with `human_` are the tester's answers. They are `skip` in unattended runs.

A run on Xvfb, a dummy driver or a headless compositor is a virtual test. Do not record it as a hardware result.

## Tests

```bash
cargo test -p perdeon-qa

# Real binary and real rescue tool on a private Xvfb (Linux)
cargo build --release -p perdeon
PERDEON_QA_TEST_BIN=target/release/perdeon cargo test -p perdeon-qa -- --ignored
```

Debug builds read `PERDEON_QA_TEST_PROC_ROOT` and `PERDEON_QA_TEST_PANIC_AT`. Release builds contain neither, so no environment variable can weaken the safety checks of a kit.
