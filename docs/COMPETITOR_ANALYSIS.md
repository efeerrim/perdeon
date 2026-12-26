# Competitor & Ecosystem Analysis

This document situates **Perdeon** honestly within the existing multi-monitor, display automation, pointer confinement, and digital signage ecosystem across Linux, Windows, and macOS. Strengths of existing tools are acknowledged fairly; no unverified uniqueness claims are made.

## 1. Comparison Matrix

| Tool | Primary Platform(s) | License / Model | Core Focus | Strengths | Gaps Relative to Perdeon's Scope |
|---|---|---|---|---|---|
| **DisplayFusion** | Windows | Proprietary (Freemium / Paid Pro) | Full Windows multi-monitor suite (taskbars, triggers, window management, monitor profiles, cursor lock) | Extremely mature Windows feature set, multi-monitor taskbars, scripted triggers | Windows-only, proprietary, heavier .NET runtime, no native Linux/macOS support, no built-in MCP/JSON automation contract |
| **Dual Monitor Tools (DMT)** | Windows | GPL-3.0 (Open Source) | Cursor lock/sticky edges, wallpaper changer, swap screen | Free, open source, reliable cursor locking on Windows | Windows-only, no dynamic app-triggered mirroring, no secondary privacy curtain orchestration, no CLI/MCP API |
| **UltraMon** | Windows | Proprietary (Paid) | Multi-monitor taskbars, mirroring, display profiles | Classic lightweight mirroring and profile switching on Windows | Windows-only, proprietary, slower recent update cadence, no modern cross-platform CLI/MCP |
| **Little Big Mouse** | Windows | GPL-3.0 (Open Source) | DPI-aware cross-monitor cursor scaling & boundary clamping | Best-in-class physical-DPI cursor transitions on Windows | Windows-only, cursor-only utility (no poster curtains or display mirroring) |
| **BetterDisplay** | macOS | Proprietary (Freemium / Paid Pro) | HiDPI/virtual displays, DDC/CI brightness, display mirroring/streaming, display config | Deep macOS display expertise, virtual screens, DDC/CI hardware control | macOS-only, proprietary, not designed around cross-platform app-triggered curtain-to-mirror automation |
| **Lunar** | macOS | Proprietary (Freemium / Paid Pro) | Adaptive brightness, DDC/CI, blackout mode, display sync | Excellent hardware brightness/blackout UX on macOS | macOS-only, proprietary, focused on brightness/blackout rather than branded poster curtains + app-triggered mirroring |
| **autorandr** | Linux (X11) | GPL-3.0 (Open Source) | Automatic RandR profile switching on hotplug | Battle-tested, simple CLI/udev integration for X11 hotplug | X11-only, no poster curtain surfaces, no pointer confinement, no app-process trigger engine |
| **kanshi** | Linux (Wayland wlroots) | MIT (Open Source) | Dynamic `zwlr_output_management_v1` hotplug profile daemon | Lightweight, native wlroots Wayland standard | wlroots-only, layout profiles only (no poster curtains, no app-triggered mirroring, no GUI/MCP) |
| **wdisplays** | Linux (Wayland wlroots) | GPL-3.0 (Open Source) | Interactive GUI for `zwlr_output_management_v1` layout arrangement | Clean visual display arranger for Sway/wlroots | Interactive layout configurator only (not a background curtain/automation daemon) |
| **Screenly Anthias** | Raspberry Pi / Linux | Apache-2.0 (Open Source) | Dedicated single-purpose digital signage OS/appliance | Mature playlist scheduling, web dashboard, dedicated signage hardware | Appliance/kiosk model (takes over dedicated Pi/device rather than managing a user's live dual-display workstation) |
| **info-beamer** | Raspberry Pi / Linux | Proprietary / Commercial SaaS | Fleet digital signage & multi-screen video walls | Reliable commercial fleet signage and hardware sync | Cloud/fleet signage product; not a local workstation secondary-screen curtain + mirroring daemon |

## 2. Where Perdeon Fits (Honest Differentiation)

Perdeon is **not** trying to replace full window managers, DDC/CI brightness tools (like BetterDisplay/Lunar), multi-monitor taskbar suites (like DisplayFusion), or Raspberry Pi fleet signage appliances (like Anthias/info-beamer).

Perdeon's specific focus is the **live multi-display workstation curtain & automation workflow**:

1. **Unified Curtain + Dynamic Mirror + Confinement Lifecycle:** Keep secondary displays showing a crisp poster/curtain (with optional strict layer protection and pointer confinement), automatically switch to mirroring when chosen applications or external sessions start, and cleanly restore high-resolution extended poster mode after a configurable grace delay — with crash/sleep recovery.
2. **Single Open-Source (`MIT OR Apache-2.0`), Offline-First Rust Codebase Across OSes:** Pure native Rust (`#![forbid(unsafe_code)]` in `perdeon`), ~7.2 MB headless binary, ~8.7–10.3 MB idle RSS, zero Electron, zero cloud dependency.
3. **AI-Friendly & Script-Friendly by Design:** First-class non-interactive `--json` CLI, Draft 2020-12 JSON Schema, comment-preserving partial config patching with `--dry-run` diff and `.bak` rollback, plus an optional local stdio MCP server (`perdeon mcp`) sharing the exact same control layer as the GUI.
4. **Honest Platform Semantics:** Runtime-queryable capability matrix (`supported`, `degraded`, `permission_required`, `unsupported`) that clearly communicates OS/compositor boundaries (e.g., Wayland pointer confinement, GNOME Mutter layer-shell absence, macOS Accessibility permission) instead of silent failures.
