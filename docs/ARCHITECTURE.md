# Perdeon Architecture

> **Perdeon — Your displays, your rules.**

## 1. Design Goals

- **Offline-first & local:** Every core function runs locally without internet access, cloud accounts, telemetry, or AI models.
- **Rust-first & lightweight:** The gallery and animation code ship in the binary. Only user video needs media tools.
- **Memory safety boundary:** The main `perdeon` crate enforces `#![forbid(unsafe_code)]` unconditionally across every operating system. Unavoidable Windows Win32 and macOS CoreGraphics/AppKit FFI calls are isolated in a small, audited `crates/perdeon-native` crate (`#![deny(unsafe_code)]` on Windows/macOS, `#![forbid(unsafe_code)]` on Linux).
- **Single Control API:** CLI, GUI, local stdio MCP server, and Linux D-Bus facade all route through the same `ControlService` and cross-platform local IPC protocol so changes made in one interface stay consistent across every other interface.
- **Honest platform capabilities:** Unsupported or permission-gated capabilities are reported explicitly at runtime via `PlatformCapabilities` (`supported`, `degraded`, `permission_required`, `unsupported`).

## 2. Workspace Layout (2 Crates)

```text
perdeon (root crate — #![forbid(unsafe_code)])
├── src/core/
│   ├── types.rs          # Display topology, Rect, EffectiveMode, ControlMode, LayoutPlan
│   ├── layout.rs         # Rotation-aware multi-monitor layout planner & idempotency checks
│   ├── backend.rs        # DisplayBackend trait + PendingArtworkJob contract
│   ├── capabilities.rs   # Runtime PlatformCapabilities & OS permission discovery
│   ├── automation.rs     # Deterministic priority AutomationEngine (process/window/schedule/session)
│   └── control.rs        # ControlService, versioned ApiEnvelope, ErrorCode, JSON Schema, diff/patch/migrate/diagnose
├── src/config.rs         # Versioned TOML schema, comment-preserving toml_edit save, flock, .bak rollback, corrupt recovery
├── src/modes.rs          # ModeController state machine (Poster/Mirror/Auto, hysteresis, grace, sleep/wake, snapshot recovery)
├── src/poster.rs         # Lanczos3 background/logo composition & ArtworkSignature tracking
├── src/jail.rs           # One-way directional barrier geometry & 3+ monitor PointerPolicy planning
├── src/ipc/mod.rs        # Local Unix socket (0600) / Windows Named Pipe JSON-RPC + live event streaming
├── src/cli.rs            # Programmatic CLI (`--json`, dry-run, diff, apply, rollback, diagnose, events, mcp)
├── src/mcp/mod.rs        # Local stdio JSON-RPC 2.0 MCP server (26 typed tools, 3 resources, zero shell escape)
├── src/daemon.rs         # Event-driven daemon loop (Linux X11, Linux Wayland, Windows, macOS)
├── src/platform/
│   ├── mod.rs            # Display server detection & platform dispatch
│   ├── wayland/          # Pure-Rust zwlr_output_management_v1, zwlr_layer_shell_v1 + wl_shm, wl_output, Hyprland/Sway/Mutter/KScreen
│   ├── windows_backend.rs
│   └── macos_backend.rs
├── src/x11/              # Pure-Rust x11rb RandR 1.5, XFixes 5 one-way barriers, EWMH/Strict window guard, EnterNotify clamping
├── src/gui/              # Modular eframe/egui Settings app using IpcClient directly + cached theme Palette
└── crates/perdeon-native # Thin audited FFI bridge (Win32 CCD/GDI/User32/WTS/Registry; macOS CoreGraphics/AppKit/AX)
```

## 3. Data & Control Flow

```mermaid
flowchart TD
    CLI[CLI --json / human] --> IPC[Local IPC Client / ControlService]
    GUI[Settings GUI eframe/egui] --> IPC
    MCP[Local stdio MCP Server] --> IPC
    DBUS[Linux D-Bus Facade] --> DAEMON
    IPC --> DAEMON[Daemon Event Loop]
    DAEMON --> SM[ModeController + AutomationEngine]
    DAEMON --> CFG[Versioned Config + toml_edit + .bak Rollback]
    DAEMON --> ART[spawn_blocking Artwork Worker]
    SM --> BE[DisplayBackend Trait]
    BE --> X11[Linux X11 x11rb]
    BE --> WL[Linux Wayland Protocols + Compositors]
    BE --> WIN[Windows 10/11 Win32]
    BE --> MAC[macOS 12+ CoreGraphics/AppKit]
    WIN --> FFI[crates/perdeon-native]
    MAC --> FFI
```

## 4. Non-Blocking Artwork & Zero-Flash Transitions

1. When transitioning `Mirror -> Poster` (or on hotplug/reload), `DisplayBackend::sync_poster_windows_nonblocking` immediately paints a solid `background_color` curtain (<2 ms) so underlying windows are never briefly exposed while 4K artwork scales.
2. Image decoding and Lanczos3 scaling run off the event loop in `tokio::task::spawn_blocking`.
3. Once finished, the daemon calls `controller.apply_composed_poster(...)`, atomically uploading the finished Pixmap / SHM buffer / DIB / NSImage without stalling IPC, D-Bus, or trigger checks.

## 5. Crash & Failure Recovery

- **Display rollback:** Failed mirror or layout switches restore prior CRTCs + primary + virtual screen size (X11), prior CCD `DISPLAYCONFIG_PATH_INFO`/`MODE_INFO` (Windows), or prior `CGDisplayConfig` origins/mirror state (macOS), and re-arm the pointer jail and strict window guard.
- **Persistent state snapshot (`state.json`):** Stores pre-mirror modes, positions, and primary output so even after `SIGKILL` or power loss, restarting Perdeon restores clean multi-monitor geometry.
- **Config safety:** Every write acquires an advisory file lock (`fs4`), preserves comments via `toml_edit`, rotates the prior valid file to `config.toml.bak`, flushes via `sync_all()`, and atomically renames. Corrupt configs are quarantined to `config.toml.corrupt.<timestamp>` rather than silently discarded.

## 6. Functions in Technical Terms

- **Poster Curtain Mode:** Displays a high-resolution background image, solid color, and optional transparent logo on chosen secondary displays without stealing keyboard focus. Supports **Standard** (wallpaper curtain) and **Strict** (raised above normal windows with optional stray-window evacuation) modes, with non-blocking Lanczos3 composition so transitions never flash desktop windows.
- **Dynamic Mirroring & Automation:** Automatically mirrors your primary display when configured applications start (e.g., remote desktop clients, media players, presentation tools), when an external session hook fires, or on deterministic priority/schedule rules, then restores full resolution and poster mode after a configurable grace period.
- **Pointer Confinement:** Prevents accidental cursor travel onto poster displays while keeping multi-monitor work setups (3+ displays) free (`block_poster_outputs`, `primary_only`, or `disabled`). Uses one-way XFixes 5 barriers + touchscreen `EnterNotify` clamping on Linux X11, `ClipCursor` on Windows, and a permission-free guard that puts the pointer back on macOS, with an optional strict one that needs Accessibility (and honestly reports `unsupported` on Wayland).
- **Safe Recovery:** Captures display layout snapshots before switching, rolls back on failure, preserves `state.json` for `SIGKILL`/crash recovery, handles sleep/wake/lock events, and protects `config.toml` with advisory locks, comment-preserving `toml_edit` writes, `.bak` rollback, and corrupt-file quarantine.
- **Local control.** The GUI, JSON CLI and optional stdio MCP server use the same control API. The only built-in
  network client is the optional release checker.

### Poster playback and release checks

`src/presets.rs` stores stable IDs and draws two periodic scenes. `src/video` owns one playback session per
poster layout. Identically sized outputs share a frame. A bounded channel keeps late frames out of the next
session. File playback requests hardware decode where available and falls back to software. Only one output
feeds audio. Long pauses release a seekable decoder. A paused scene waits for controls without a frame tick.
The display controller owns the opaque curtain independently of these tasks.

`src/updates` stores consent and release state in the user state directory. GUI and daemon use the same file
lock. HTTP and digest checks run outside the display event loop. Platform notifications contain local text only.
See the [trust and recovery boundaries](PRIVACY_AND_SECURITY.md).

## 7. Measured Footprint (Linux x86_64)

Measured on Ubuntu 24.04.5 (`Xvfb` + `dbus-run-session`, release build with thin LTO + stripped symbols), before the window was redesigned and the tray icon became part of the default build:

| Metric | Headless Binary (`--no-default-features`) | Default Binary (`gui`) |
|---|---|---|
| Binary size | `7.2 MB` | `14 MB` (`.deb`: `4.58 MB`) |
| Shared libs (`ldd`) | `libc`, `libm`, `libgcc_s` only | `libc`, `libm`, `libgcc_s` only |
| Daemon startup (`status --json` ready) | `79 ms` | `64 ms` |
| Idle memory (`VmRSS`, 10s) | `8.66 MB -> 8.79 MB` | `10.15 MB -> 10.27 MB` |
| Idle CPU (10s window) | `0.20%` (`2 ticks`) | `0.10%` (`1 tick`) |
