# Changelog

All notable changes to **Perdeon** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [0.4.0-beta.1] (2027-01-02)

- Added five stills, two procedural loops and local video with speed, pause, loop, mute and resolution feedback.
- Added independent opt-in release checks and downloads, release notes and verification before revealing a package.
- Kept installation manual. Package-manager installations only receive release notices.
- Kept the curtain in place on decoder failure and stopped playback when locking, sleeping or switching to a mirror.
- Improved recovery after unplugging a display or restarting with a changed layout. The window flags an ambiguous main display.
- Signed and notarized the Universal DMG and the Mac app. Corrected a Turkish time unit in the English settings.
- We did not test this beta with two physical monitors. A crash can expose the desktop or leave mirroring active.

[Release notes in English and Turkish](docs/RELEASE_NOTES_0.4.0-beta.1.md)

## [0.3.0-beta.2] (2026-12-26)

### Changed
- Perdeon is now under **GPL-3.0-or-later** instead of MIT or Apache-2.0. Earlier copies keep their original licenses.
  Nothing changed in what Perdeon does.
- `THIRD_PARTY_LICENSES.md` now holds the copyright notices and the license texts of the libraries inside the program.

## Initial public feature set (2026-12-26)

The first public version. Linux X11, Linux Wayland and Windows 11 are **Beta**. Windows 10 and macOS (Apple Silicon and
Intel) are **Experimental**. The limitations of each system are in the [known limitations](docs/KNOWN_LIMITATIONS.md), rarer ones
under *Known limits* below.

### Added
- **Installation without a terminal:** the macOS disk image opens as a window with Perdeon and the Applications folder. There is
  an `.rpm` package for Fedora. The `.deb` and `.rpm` packages describe Perdeon to the software centers of Linux, and removing
  them ends the running service. Guides in English and Turkish.
- **Package managers:** a Homebrew cask and a signed repository for APT and DNF. An AUR recipe and WinGet manifests are prepared;
  [docs/PACKAGING.md](docs/PACKAGING.md) lists what each one is waiting for.
- **Universal Core & Capability Model:** 2-crate Rust workspace (`perdeon` with `#![forbid(unsafe_code)]` + thin `crates/perdeon-native` FFI layer), runtime-queryable `PlatformCapabilities` (`supported` / `degraded` / `permission_required` / `unsupported`), deterministic priority `AutomationEngine` (processes, window class/title, external session, overnight `HH:MM` schedules, named profiles), and single authoritative `ControlService`.
- **Cross-Platform Local IPC:** User-private Unix domain socket (`0600`) on Linux/macOS and local-only Named Pipe (`reject_remote_clients`) on Windows with versioned JSON-RPC (`api_version = "1.0"`) and live event streaming (`subscribe_events`). Linux preserves D-Bus (`tr.perdeon.PerDeon`) compatibility.
- **First-Class Programmatic CLI & Config Schema:** Global `--json` versioned envelope, meaningful exit codes (`1..9`), `capabilities`, `displays`, `confirm`, `quit`, `poster set`, `pointer set`, `trigger list|add|remove|policy`, `profile list|set|apply|remove`, `config validate|get|schema|diff|apply|migrate|rollback`, `diagnose`, `events`, and `mcp`.
- **Optional Local Stdio MCP Server (`perdeon mcp`):** 26 typed tools + 3 read-only resources (`resources/templates/list`, strict JSON-RPC 2.0, `2024-11-05`/`2025-03-26`/`2025-06-18` protocol negotiation) over `stdin`/`stdout`, zero network listeners, zero arbitrary shell/filesystem tools.
- **Native Linux Wayland Backends:** Pure-Rust `zwlr_output_management_v1`, `zwlr_layer_shell_v1` + `wl_shm` curtain surfaces, `wl_output` v4 fallback, Hyprland native Unix socket IPC, Sway native `i3-ipc`, GNOME Mutter `org.gnome.Mutter.DisplayConfig` D-Bus + optional GNOME Shell 45–51 curtain extension (`contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev`), and KDE `kscreen-doctor` adapter — with honest capability reporting (never faking XWayland, Cinnamon Wayland, or global pointer confinement).
- **Windows 10 (build 14393+) & Windows 11 Native Backend:** Win32 CCD `QueryDisplayConfig` / `SetDisplayConfig` with crash-safe snapshot rollback, dynamic Per-Monitor V2/V1 DPI awareness, non-activating `WS_EX_NOACTIVATE` borderless poster host, native `Shell_NotifyIconW` taskbar tray (Poster/Mirror/Auto/Settings/Quit + `TaskbarCreated` recovery), `ClipCursor` confinement, session-filtered `CreateToolhelp32Snapshot`, `WM_POWERBROADCAST` / `WTSRegisterSessionNotification` / `WM_DISPLAYCHANGE` / `WM_ENDSESSION` events, `HKCU\...\Run` user autostart via console-free `perdeonw.exe`, Inno Setup & portable packaging scripts.
- **macOS 12+ (Apple Silicon & Intel) Native Backend:** Main-thread `NSApplication` (`Accessory` policy) daemon host bridging Tokio via `dispatch_async_f`, public CoreGraphics (`CGGetOnlineDisplayList`) display discovery & session-scoped mirroring/origin rollback (anchoring primary at `0,0`), non-activating `NSPanel` poster surfaces across Spaces, native `NSStatusItem` menu bar, `NSWorkspace` sleep/wake, `NSDistributedNotificationCenter` screen lock/unlock, `CGDisplayRegisterReconfigurationCallback` hotplug, Accessibility-gated `CGEventTap` pointer confinement, UID-filtered `libproc` process discovery, `LaunchAgent` install, and universal `.app`/`.dmg`/Homebrew packaging templates.
- **Reusable Agent Skill, GLIBC 2.31 Builds, Provenance & Safe QA Harnesses:** General-purpose `skills/perdeon/SKILL.md` verified with live Hermes MCP discovery, Debian 11 GLIBC 2.31 container build infra, SHA-pinned GitHub Actions with SLSA build provenance (`actions/attest-build-provenance`) + unified `SHA256SUMS.txt`, and reversible cross-platform hardware QA harnesses (`scripts/qa/`).
- **Modular IPC GUI & i18n:** Replaced CLI subprocess polling with direct `IpcClient`, cached theme `Palette`, added Profiles & Pending Diff Preview + Rollback, Capabilities & Permissions, Diagnostics, Protection Mode, Pointer Policy, and Automation Policy controls, plus EN/TR localization across GUI and Cinnamon applet.
- **Packaging, CI & Privacy Hardening:** `.deb`, `.rpm` spec, Arch `PKGBUILD`, AppImage, Inno Setup, macOS universal `.dmg`, GitHub Actions CI/Release workflows, `scripts/privacy-scan.sh`, and comprehensive open-source documentation.

### Changed for the beta: a window for everyone
- macOS: the app has its icon in Finder, the Dock, the app switcher and the list of apps. The window no
  longer replaces it with a small picture. The menu bar shows the Perdeon mark in one color that follows
  the light or dark menu bar: the second screen is filled while the poster covers it and empty while your
  screen is shared.
- Windows: the icon has a 256 pixel version, so large icons are sharp.
- macOS: keeping the pointer off the poster needs no permission any more. The pointer is put back within
  milliseconds after it has left. The guard that holds it back completely is still there as a choice in the
  advanced settings (`general.pointer_guard`, `perdeon pointer guard`), and stays in use for those who had
  given the permission. The setup no longer asks for it.
- macOS: the pointer no longer trembles at the right and lower edge of a screen or on the way from one
  working screen to the next.
- **First start:** a short setup finds the screens, asks which one shows the poster, takes a picture or a color, offers automatic sharing and leads through the permissions the system asks for. With one screen it says so and continues when the second one is connected. Existing settings are kept and setup does not start again by itself.
- **Home:** shows the screens as they stand, what is on them, and three choices: *Show the poster*, *Share my screen*, *Automatic*. Problems are described in plain words with a button that solves them.
- **Settings in two levels:** screens, poster and logo, automatic sharing, start with the computer, language and appearance in front. Rules, pointer and privacy policies, timing, diagnostics, CLI and MCP, import and export and the capability matrix are complete under *Advanced settings*.
- **`perdeon` without arguments** opens the window and starts the background service. `perdeon settings` opens only the window. All other commands, their output and the MCP tools are unchanged.
- **Tray icon:** part of the default Linux build, with menus in Turkish and English on every system. A click opens the window.
- **New setups on Windows and GNOME use `strict` protection,** because the taskbar or the overview could cover the poster in `standard`.
- **Fixed:** choosing a file ended the program on Linux.
- **Windows:** the window draws with DirectX 12 instead of OpenGL, so it also opens on computers without a graphics driver. If a window still cannot open, a message says so and what to do. The programs, the taskbar and the notification area show the Perdeon icon. The installer asks one page of questions, updates and uninstalls while Perdeon is open, and leaves no program files behind. Screens that do not tell their name are called "Screen 1" and "Screen 2" instead of `DISPLAY2`.
- The design no longer falls back to the plain look of the toolkit when the system reports its light or dark theme (Windows, macOS), and the title bar follows the chosen appearance. The dialogs for the poster and the logo start in the pictures folder.
- **Fixed:** the Tab key could reach controls below the visible part of a page without bringing them
  into view.
- **Fixed (macOS):** the poster left the menu bar, the Dock and app windows in view. With `strict` it now lies
  just below the level of the screen saver and covers the whole display; the main screen stays as it is.
- **New setups use `strict` protection on every system.** Existing settings are kept. On Wayland `strict`
  uses the overlay layer, because panels and notifications live in the top layer.
- **Fixed (macOS):** the button for the pointer permission did nothing once macOS had turned the question
  down, and macOS 27.3 no longer asks at all. The button now opens the right page of System Settings, and the
  steps fit the version of macOS. The window moves off the poster screen by itself.

### Fixed (0.3.0-rc.1)
Running the release candidate on virtual display servers and on native CI runners turned up 82 defects. 81 are fixed; the remaining one is listed under Known limits. (The message of commit `bfaa31a` says 83 and 82; that count was wrong.) An independent review of those fixes then confirmed 39 more defects, most of them older than the fixes. All 39 are fixed. A second review confirmed 24 defects in that work, more than half of them caused by the fixes themselves; these are fixed as well. A third review found no critical defect. Its two serious ones are fixed, the others are listed in [`docs/BACKLOG.md`](docs/BACKLOG.md).

- **Layout:** starting Perdeon no longer changes a valid extended layout. Changes you make in the display settings are kept, a display you switch off stays off, and quitting puts the original layout back, even if displays joined, left or returned meanwhile. If you mirrored the displays before Perdeon started, they are mirrored again. Mirroring is refused when the recovery data cannot be saved, and success is reported only after the layout was read back.
- **Your screens come first:** the poster never covers the main display on a guess. While no display is marked as primary, the last known one keeps that role, and a display listed in `poster_outputs` is never taken for the main one. KDE without `kscreen-doctor` needs `general.primary` or `poster_outputs`. A primary that is closed, unplugged or switched off keeps its role and comes back to it. While it is off, `mode poster` says so.
- **Mirroring:** extending the displays in the system settings ends the mirror, exactly like `perdeon mode poster`. Plugging in one display leaves a mirror you made with another alone. An automatic mirror that disturbed the screens and failed is not repeated until the displays change or you ask for it. A mirror that appears late is still undone on quit, and sleep or a short failure of the display server no longer ends one. A display that stays off is named in the status and tried again.
- **Linux X11:** a window manager can no longer interfere while the layout changes. In rare cases this kept Cinnamon from returning from the mirror.
- **Replugged displays:** they get their place back, and quitting neither switches them off nor moves them.
- **`restore_mode`:** `"max"` and `"WxH@Hz"` enforce only the mode. Positions and rotation belong to you. A game that changes the resolution no longer makes Perdeon forget your layout, also when it ends during a mirror.
- **Sleep and lock:** locking or unlocking the screen changes nothing in the mode. After a resume the layout changes at most once.
- **Start:** a missing poster picture or logo no longer keeps Perdeon from starting, which also blocked the recovery after a crash. The plain colour is shown until the file is back. A picture on a network share that does not answer no longer holds up the start, `status` or `quit`.
- **Isolation:** an instance with its own state directory or endpoint no longer reaches another daemon over D-Bus, and a live socket is never taken over. `install-user` and `uninstall-user` refuse to run in such an instance.
- **CLI:** the daemon's own error and exit code are shown instead of "daemon is not running". Every call has a time limit. `perdeon status` also shows the current problem in its table. A second daemon exits with 9. A saved change that the running daemon refuses is an error with `reload_error` in the JSON. If the change is in effect but the screens could not follow it, the command succeeds with a `reload_warning`. A picture that was already missing does not block other changes. `quit` returns when the process has really ended, after 15 s at most. `profile set` keeps the fields you do not give.
- **Config:** writes keep comments, permissions and symlinks. An unreadable file is kept as a copy before it is replaced. The settings window no longer overwrites changes made meanwhile by the CLI or an MCP client. `config rollback` keeps the file it replaces under a name of its own (`config.toml.before-rollback.<time>.<pid>`) and leaves the backup alone, so a second rollback changes nothing. A lock file left by `sudo` no longer blocks you, and a stuck writer is reported after 5 s.
- **MCP:** arguments are checked against the advertised schema before a tool runs. `preview_config_changes` requires `patch`, as its schema always said.
- **Wayland:** GNOME and KDE calls no longer crash the daemon. Posters follow scale, rotation and artwork changes. Mirroring works on Hyprland 0.57 and is reported as unsupported on Plasma versions without a mirror command. The daemon ends when the compositor dies. A lost curtain connection is opened again, and `mode poster` fails with the names of displays it could not cover. GNOME keeps its scales through a crash while mirrored. On KDE, Hyprland and GNOME, monitors that mirrored each other before Perdeon started do so again after quitting. If one monitor cannot be covered, the others still get their artwork. Artwork that changed during a mirror is shown on GNOME too.
- **GNOME extension 1.2:** curtains disappear with the daemon or the monitor, and two running instances no longer remove each other's curtains. Copy the extension files again and sign in again to update. Perdeon says when the installed extension is older than the program.
- **Windows:** mirroring does not return after a reboot, a polite close request ends the daemon, and mirroring is refused if it would also cover a display you work on or wake one that is switched off. A poster that Windows moved to another display after sleep goes back. Displays you had mirrored in part, such as a projector that copies one screen, are mirrored again after a mirror and on quit, also when the mirror failed or another display is gone. An output without a monitor no longer blocks mirroring.
- **macOS:** the standard poster covers the desktop icons, process triggers see all running programs, only the planned displays are mirrored, and a quit during start-up is no longer lost.
- **Rescue tool:** it reads the resolution on Windows machines whose driver lacks virtual mode support. Before, it took a changed resolution for an unchanged one.

### Known limits
- Windows with three displays: if you duplicated the main one with another one yourself, the poster may stay away from the third display after a mirror.
- Windows: if a TV is switched off before the mirror ends, Windows can mirror again once the TV is back on. `Windows + P`, Extend ends it.
- Windows does not restart Perdeon after a crash. If that happens while mirrored, the displays stay mirrored until Perdeon is started again; `Windows + P`, Extend ends it by hand.
- Windows can only mirror all connected displays at once. Mirroring is refused if one of them is switched off or is not a poster output. Unplug it, or switch it on and add it to `poster_outputs`.
- Windows: if you had mirrored all displays yourself, or Perdeon crashed while mirrored, leaving the mirror can also separate two displays that copied each other before. The log says so. If you quit from poster mode, such a copy is back only until the next restart of Windows.
- `mode poster` and `mode mirror` succeed even if one display stays off. The status names it.
- A primary display that you choose during a mirror is not kept. A display you switch off during a mirror is on again after a crash until you quit.
- Quitting during a full-screen game that changed the resolution leaves the layout as it is.
- After a crash, the original layout may not come back completely if the primary display was unplugged or off at that time, or if the display server is slow. No case is known in which the screens stay dark.
- If the original layout cannot be put back on quit, the reason is only in the log. `perdeon quit` does not show it.
- "Quit" in the macOS Activity Monitor ends Perdeon without its shutdown, so an active mirror stays until the next start or sign-out.

### Fixed (Phase 1 Security & Reliability Hardening)
- Added `ProtectionMode::Strict` (`_NET_WM_STATE_ABOVE`, foreign-window guard, stray-window evacuation) and non-blocking poster composition to eliminate Mirror->Poster desktop flashes and main-loop blocking.
- Fixed bi-directional XFixes barrier trap with exact one-way `BarrierDirectionMask` flags, added 3+ monitor `PointerPolicy::BlockPosterOutputs`, and added `EnterNotify` clamping for touchscreens/tablets.
- Fixed `apply_mirror()` failure rollback to restore pointer jail, strict guard, and poster windows; fixed full RandR rollback (CRTCs, primary, virtual screen size) and 90°/270° rotated display planning.
- Fixed `InstanceLock` drop unlink race, made `systemd-logind` sleep inhibitor conditional on `poster_on_sleep`, wired full live `SIGHUP`/`Reload` handling, added multi-user effective UID process filtering, switched Cinnamon applet to argv-array `GLib.spawn_async`, and fixed `install-user` ephemeral binary copying.
- Upgraded `Config::save` to advisory-locked, comment-preserving (`toml_edit`), `.bak`-backed atomic save with `sync_all()`, `rollback`, and corrupt-file recovery.

## [0.2.0] — 2026-04-17
- Added native `eframe`/`egui` settings GUI, sleep/wake poster guard, D-Bus interface, Cinnamon applet, and `DESIGN.md`.

## [0.1.0] — 2026-04-16
- Initial Linux/X11 Rust daemon with RandR mirroring, XFixes pointer jail, and `/proc` trigger watcher.
