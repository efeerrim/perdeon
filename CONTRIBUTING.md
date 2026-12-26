# Contributing to Perdeon

Thank you for your interest in contributing to **Perdeon — Your displays, your rules.**

## Core Engineering Principles

1. **Rust-first & `#![forbid(unsafe_code)]` in `perdeon`:** The main `perdeon` crate unconditionally forbids `unsafe` code across every OS. Unavoidable Windows Win32 and macOS CoreGraphics/AppKit FFI wrappers live strictly inside `crates/perdeon-native` (`#![deny(unsafe_code)]`) with small, audited, safe APIs.
2. **Offline-first & Lightweight:** Core functionality must never require internet access, cloud accounts, telemetry, or an LLM. Keep idle memory and CPU usage minimal; avoid polling when OS events are available; never block the main event or UI thread on image decoding/scaling.
3. **Honest Platform Capabilities:** Never fake parity via XWayland or silent no-ops. Report unsupported features honestly via `PlatformCapabilities` (`supported`, `degraded`, `permission_required`, `unsupported`).
4. **Strict Privacy Hygiene:** Never commit personal paths, machine names, hardware IDs, organization logos, credentials, or private screenshots. Always run `./scripts/privacy-scan.sh` before committing.
5. **Preserve User Configs:** Installation, upgrades, migrations, and uninstallations must never silently overwrite or delete user `config.toml` or personal artwork.

## Local Development Setup

- Rust toolchain `1.80+` (`rustup component add rustfmt clippy`)
- On Linux for X11 integration tests: `xvfb`, `dbus` (`dbus-run-session`), `xdotool`

```bash
# Format & lint
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --no-default-features -- -D warnings

# Run unit, CLI JSON, MCP, Wayland, GUI contrast, and IPC tests
cargo test --workspace

# Run virtual X11 + D-Bus integration tests (Linux)
cargo test --test x11_integration -- --ignored --nocapture

# Run privacy boundary check
./scripts/privacy-scan.sh
```

## Pull Request Checklist

- [ ] Code formatted (`cargo fmt`) and passes `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Regression tests added for bug fixes or new behavior.
- [ ] User-facing docs updated accurately (no unimplemented features advertised as done).
- [ ] `./scripts/privacy-scan.sh` passes with 0 findings.
- [ ] Changes are scoped, focused, and dual-licensed under `MIT OR Apache-2.0`.

## Licensing

By submitting a contribution to Perdeon, you agree that your contribution is dual-licensed under `MIT OR Apache-2.0` (see [`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), and [`LICENSE-APACHE`](LICENSE-APACHE)).
