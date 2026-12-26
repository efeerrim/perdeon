# Perdeon — Your displays, your rules.

> Shows a poster of your choice on the screen that faces other people, and shares your own screen only when you want it to. For Linux, Windows and macOS. Works offline, without an account.

[Türkçe Dokümantasyon (`docs/README.tr.md`)](docs/README.tr.md) · [Architecture](docs/ARCHITECTURE.md) · [Platform Matrix](docs/PLATFORM_MATRIX.md) · [Installation](docs/INSTALLATION.md) · [CLI Reference](docs/CLI_REFERENCE.md) · [MCP Guide](docs/MCP_GUIDE.md) · [Security & Privacy](docs/PRIVACY_AND_SECURITY.md)

---

## Using Perdeon

You need two screens: the one you work on and the one other people look at (a patient, a customer, a class, visitors).

1. Install the package for your system ([Installation](docs/INSTALLATION.md)) and open **Perdeon** like any other program.
2. The first start finds your screens and asks which one should show the poster. Choose a picture or a plain color.
3. From then on the window has three choices:
   - **Show the poster:** the other screen shows your poster while you work.
   - **Share my screen:** the other screen shows the same as yours.
   - **Automatic:** sharing starts when a program you picked opens, and the poster returns when it closes.

You can close the window. Perdeon keeps running and stays within reach in the notification area or the macOS menu bar.
No step needs a terminal. The command line and the MCP server below are there for those who want them.

## Beta Status

The first public version is **0.3.0-beta.1**. *Beta* means that the main functions worked in the tests named below.
*Experimental* means that little was tested and that things may not work.

| System | Status | What was tested |
|---|---|---|
| Linux X11 | **Beta** | Virtual screens on Debian, Ubuntu, Fedora and Arch |
| Linux Wayland | **Beta**, with fewer functions (below) | KDE Plasma 6 and GNOME in a virtual machine; other desktops in containers |
| Windows 11 | **Beta** | Windows 11 24H2 in a virtual machine with two virtual screens |
| Windows 10 | **Experimental** | Never run |
| macOS, Apple Silicon | **Experimental** | One Mac with macOS 27.3; its second screen was a simulated one |
| macOS, Intel | **Experimental** | Built and started on a build server with one screen, never used by a person |

Virtual screens are not real monitors. No system has been through the complete test with two physical monitors yet.

## Known Limitations

**All systems**
- The packages are not signed by Microsoft or Apple. Windows and macOS warn before the first start;
  [Installation](docs/INSTALLATION.md#before-the-first-start) says what to do.
- Perdeon does not update itself.
- Screen readers do not see the window yet. The keyboard works everywhere.
- After a crash while the screen is shared, the screens can stay mirrored until Perdeon starts again.

**Linux Wayland**
- The pointer cannot be kept off the poster screen. Wayland does not allow it.
- GNOME shows the poster only with the included extension.
- KDE Plasma shares the screen only in versions whose `kscreen-doctor` can mirror (6.8.4 can, 6.3.6 cannot).
- Sway and similar desktops show the poster but cannot share the screen. Hyprland can do both.
- Cinnamon on Wayland can do neither. Use its X11 session.

**Windows**
- Sharing works only with all connected screens at once. It is refused while one of them is switched off or is not a poster screen.
- Windows does not start Perdeon again after a crash. `Windows + P`, then *Extend*, ends a mirror by hand.
- If a TV is switched off before sharing ends, Windows can mirror again when the TV is back on.

**macOS**
- The pointer can show up on the poster for a moment before it is put back. A stricter guard is in the advanced
  settings and needs a permission, which macOS forgets with every update of Perdeon.
- With the poster screen arranged below yours, macOS moves the Dock there, behind the poster. Arrange it beside or above.
- The service uses about 2 to 3% of one processor core all the time.
- Sharing the screen has not been tried on a Mac with two real screens.

Rarer cases are in the [changelog](CHANGELOG.md#known-limits) and the [backlog](docs/BACKLOG.md).

## What Perdeon Does

Perdeon turns secondary monitors, presentation TVs, reception screens, classroom projectors, or patient-facing displays into clean, rule-driven surfaces:

- **Poster Curtain Mode:** Displays a high-resolution background image, solid color, and optional transparent logo on chosen secondary displays without stealing keyboard focus. Supports **Standard** (wallpaper curtain) and **Strict** (raised above normal windows with optional stray-window evacuation) modes, with non-blocking Lanczos3 composition so transitions never flash desktop windows.
- **Dynamic Mirroring & Automation:** Automatically mirrors your primary display when configured applications start (e.g., remote desktop clients, media players, presentation tools), when an external session hook fires, or on deterministic priority/schedule rules — then restores full resolution and poster mode after a configurable grace period.
- **Pointer Confinement:** Prevents accidental cursor travel onto poster displays while keeping multi-monitor work setups (3+ displays) free (`block_poster_outputs`, `primary_only`, or `disabled`). Uses one-way XFixes 5 barriers + touchscreen `EnterNotify` clamping on Linux X11, `ClipCursor` on Windows, and a permission-free guard that puts the pointer back on macOS, with an optional strict one that needs Accessibility (and honestly reports `unsupported` on Wayland).
- **Safe Recovery:** Captures display layout snapshots before switching, rolls back on failure, preserves `state.json` for `SIGKILL`/crash recovery, handles sleep/wake/lock events, and protects `config.toml` with advisory locks, comment-preserving `toml_edit` writes, `.bak` rollback, and corrupt-file quarantine.
- **Offline-First & AI-Friendly:** Works 100% locally with zero cloud accounts, zero telemetry, and zero AI dependency. Provides a unified Control API powering the native **GUI** (`eframe`/`egui`), first-class **`--json` CLI** with Draft 2020-12 JSON Schema, and an optional local **`stdio` MCP server** (`perdeon mcp`) for agents such as Hermes Agent, Claude, and Codex.

## Platform Support Overview

Perdeon queries runtime capabilities (`perdeon capabilities --json`) and never fakes parity via XWayland or silent no-ops. See [`docs/PLATFORM_MATRIX.md`](docs/PLATFORM_MATRIX.md) for the complete breakdown.

| Platform | Display Discovery & Layout | Dynamic Mirroring | Poster Curtain | Pointer Confinement | Current Verification |
|---|---|---|---|---|---|
| **Linux X11** (Cinnamon, KDE X11, GNOME X11, XFCE, MATE, WMs) | Supported (`RandR 1.5`) | Supported | Supported (`Standard` / `Strict`) | Supported (`XFixes 5` one-way + `EnterNotify`) | Verified on virtual `Xvfb` + `dbus-run-session` & unit tests |
| **Linux Wayland** (wlroots / Hyprland / Sway / KDE KWin / GNOME Mutter) | Supported (`wlr-output-mgmt` / IPC / Mutter D-Bus / KScreen / `wl_output`) | Hyprland / Mutter; Degraded on KWin (only if `kscreen-doctor --help` lists `.mirror.`); Unsupported on Sway/generic wlr | Supported on wlroots & KWin (`zwlr_layer_shell_v1`); Optional GNOME 45–51 extension; Unsupported on Cinnamon Wayland | **Unsupported** (reported honestly) | Run on virtual outputs of live compositors; physical monitors pending |
| **Windows 10 (1607+, build 14393) & 11** | Supported (Win32 CCD + dynamic Per-Monitor V2/V1 DPI) | Supported (`SetDisplayConfig` + crash-safe rollback) | Supported (`WS_EX_NOACTIVATE` Win32 + `Shell_NotifyIconW` tray) | Supported (`ClipCursor`) | Windows 11 24H2 in a virtual machine with two virtual screens; Windows 10 not run; physical hardware pending |
| **macOS 12+ (Apple Silicon & Intel)** | Supported (`CGGetOnlineDisplayList` + `CGDisplayRegisterReconfigurationCallback`) | Supported (Session-scoped CoreGraphics) | Supported (Main-thread `NSApplication` `NSPanel` + `NSStatusItem` menu bar) | Supported (puts the pointer back, no permission); optional strict guard (`CGEventTap`, needs Accessibility) | One Apple Silicon Mac with a simulated second screen; Intel only on a build server; two physical screens pending |

## Measured Footprint (Linux x86_64)

Measured on Ubuntu 24.04.5 (`Xvfb` + `dbus-run-session`, release build with thin LTO + stripped symbols), before the window was redesigned and the tray icon became part of the default build:

| Metric | Headless Binary (`--no-default-features`) | Default Binary (`gui`) |
|---|---|---|
| Binary size | `7.2 MB` | `14 MB` (`.deb`: `4.58 MB`) |
| Shared libs (`ldd`) | `libc`, `libm`, `libgcc_s` only | `libc`, `libm`, `libgcc_s` only |
| Daemon startup (`status --json` ready) | `79 ms` | `64 ms` |
| Idle memory (`VmRSS`, 10s) | `8.66 MB -> 8.79 MB` | `10.15 MB -> 10.27 MB` |
| Idle CPU (10s window) | `0.20%` (`2 ticks`) | `0.10%` (`1 tick`) |

## Quick Start for the Command Line

```bash
# Build (Rust 1.80+)
cargo build --release --locked

# Inspect monitors & runtime platform capabilities
./target/release/perdeon displays
./target/release/perdeon capabilities

# Open the window and start the background service
./target/release/perdeon

# Open only the window
./target/release/perdeon settings

# Configure via CLI without GUI
./target/release/perdeon poster set --outputs HDMI-1 --background ~/Pictures/poster.png --dry-run
./target/release/perdeon poster set --outputs HDMI-1 --background ~/Pictures/poster.png
./target/release/perdeon trigger add remmina --grace-ms 3000

# Install user-level autostart (never overwrites existing config.toml)
./target/release/perdeon install-user
```

## AI Agent Integration (Optional Local MCP)

Add Perdeon as a local `stdio` MCP server (zero network ports, zero arbitrary shell tools — see [`docs/MCP_GUIDE.md`](docs/MCP_GUIDE.md)):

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

## Documentation Index

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — Workspace structure, `#![forbid(unsafe_code)]` FFI isolation, IPC & non-blocking artwork pipeline
- [`docs/PLATFORM_MATRIX.md`](docs/PLATFORM_MATRIX.md) — Honest feature support and verification status across all platforms
- [`docs/INSTALLATION.md`](docs/INSTALLATION.md) — Installing, updating and removing on every system without a terminal ([Türkçe](docs/INSTALLATION.tr.md))
- [`docs/PACKAGING.md`](docs/PACKAGING.md): State of Homebrew, WinGet, APT, DNF and AUR, and how a release is made
- [`docs/CLI_REFERENCE.md`](docs/CLI_REFERENCE.md) — Full CLI commands, `--json` envelope, exit codes, and scripting examples
- [`docs/MCP_GUIDE.md`](docs/MCP_GUIDE.md) — Local stdio MCP server tools, security model, and Hermes/Claude/Codex setup
- [`skills/perdeon/SKILL.md`](skills/perdeon/SKILL.md) — Reusable, personal-data-free Agent Skill for CLI and MCP automation
- [`docs/CONFIG_MIGRATION.md`](docs/CONFIG_MIGRATION.md) — Config paths, legacy compatibility, dry-run migration, rollback, and personal data isolation
- [`docs/PRIVACY_AND_SECURITY.md`](docs/PRIVACY_AND_SECURITY.md) — Threat model, Standard vs Strict curtain semantics, and OS boundaries
- [`docs/COMPETITOR_ANALYSIS.md`](docs/COMPETITOR_ANALYSIS.md) — Grounded comparison with existing display management tools
- [`docs/MANUAL_HARDWARE_TEST_MATRIX.md`](docs/MANUAL_HARDWARE_TEST_MATRIX.md) — Hardware QA checklist for Windows, macOS, Wayland, and physical Linux monitors
- [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md) — Complete crate and embedded font license notices

## License

Dual-licensed under either **MIT** ([`LICENSE-MIT`](LICENSE-MIT)) or **Apache License, Version 2.0** ([`LICENSE-APACHE`](LICENSE-APACHE)), at your option. See [`LICENSE`](LICENSE).
