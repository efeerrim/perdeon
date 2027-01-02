# Manual Hardware Verification Matrix

[Türkçe kısa kontrol listesi](BETA_CHECKLIST.tr.md)

## Quick check for 0.4.0-beta.1

Use two extended displays, a private room and sample documents. Disconnect the audience screen immediately
if anything sensitive appears. Recovery can fail.

- [ ] Verify the package. On Mac, use a browser download with Gatekeeper enabled. Record any block.
- [ ] Back up settings, end sharing and quit 0.3.0-beta.2. Check the same poster, language and screens after upgrading.
- [ ] Check the two independent opt-ins and reopen the app. A package manager should keep control of downloads.
- [ ] Check both moving presets and a local video. Check mute, pause, looping, speed and full coverage.
- [ ] Mirror a sample document, restore the poster and check alerts, pointer, panels, Dock and menu or tray controls.
- [ ] Reconnect, sleep and wake. In a safe test account terminate just the service. Record any exposed frames,
  lingering mirror and recovery. Confirm the layout after quitting.

Record system, CPU, display link, resolution, scale and failing step. Distinguish Apple Silicon from Intel
and Linux X11 from GNOME Wayland. Remove private details from reports.

Cross-compilation (`cargo check --target ...`) and virtualized `Xvfb` / wire-socket tests verify compilation, protocol framing, state transitions, and X11 basics, **but are not equivalent to physical hardware execution**. Use this matrix together with the test kits built by `packaging/rc/`: they separate the read-only, layout and pointer stages, restore the layout with an independent rescue tool, and write a sanitized report ([`scripts/qa/README.md`](../scripts/qa/README.md)). Turkish step-by-step guide: [`TEST_REHBERI.tr.md`](TEST_REHBERI.tr.md).

> **Important:** Never run experimental tests against production workstations or modify someone else's personal setup. Use dedicated test machines or clean user accounts.

## 1. Linux X11 (Physical Multi-Monitor)

| ID | Test Case | Expected Result | Status on Dev Box |
|---|---|---|---|
| **LX-01** | Dual monitors (1080p primary + 4K secondary) on Cinnamon / KDE X11 / XFCE | Secondary shows 4K poster without flash; primary stays 1080p; `perdeon status --json` matches | Virtual `Xvfb` PASS; Physical pending |
| **LX-02** | `protection_mode = "strict"` + drag/hotkey (`Super+Shift+Right`) window toward secondary | Poster stays above; stray window evacuated back to primary when `evacuate_windows = true` | Unit/X11 mock PASS; Physical WM pending |
| **LX-03** | 3-monitor desk (`DP-1` primary, `DP-2` work, `HDMI-1` poster) with `pointer_policy = "block_poster_outputs"` | Cursor moves freely between `DP-1` and `DP-2`, blocked at `HDMI-1` edge; one-way barrier lets cursor escape back if warped | Unit PASS; Physical pending |
| **LX-04** | Touchscreen tap on poster display | `EnterNotify` immediately clamps pointer back without trapping or CPU spike | Unit/code verified; Physical touch pending |
| **LX-05** | 90°/270° rotated portrait monitor + mixed DPI | Poster fills rotated effective dimensions cleanly; RandR layout preserves DPI | Unit PASS; Physical pending |
| **LX-06** | Physical HDMI unplug & replug while in Poster / Mirror mode | Primary never blanks; replug restores 4K poster & pointer barriers cleanly; after `perdeon quit` the monitor is on and in its place | FakeBackend PASS; Physical HDMI pending |
| **LX-07** | Suspend (`systemctl suspend`) -> Wake -> Screen Unlock | Delay inhibitor switches to Poster before sleep; wake reconciles 4K mode & barriers; unlocking alone never changes the mode | State machine PASS; Physical ACPI pending |
| **LX-08** | Laptop with an external monitor: close and open the lid in poster mode, also with `primary` set to the panel | The switched-off panel stays off, no poster on the only visible screen | FakeBackend PASS; Physical pending |
| **LX-09** | Plug a third monitor into a GPU whose outputs share CRTCs | The running monitors keep their picture; a refused layout is rolled back completely | Planner and rollback unit PASS; Physical pending |
| **LX-10** | Extend the displays in the system settings while mirrored | The mirror ends, the poster appears, nothing is mirrored again | Virtual Xorg PASS; Physical pending |

## 2. Linux Wayland (Live Compositors)

| ID | Compositor | Test Cases | Status |
|---|---|---|---|
| **WL-01** | **Hyprland** | `perdeon displays`, `perdeon capabilities`, layer-shell poster curtain (`Standard` & `Strict`), `perdeon mode mirror` (`keyword monitor ...,mirror,...`), return to poster | Unit + mock Unix socket PASS; Live compositor pending |
| **WL-02** | **Sway / labwc** | `zwlr_output_management_v1` discovery/layout, `zwlr_layer_shell_v1` poster surface, verify `mirror` returns honest unsupported error | Unit + protocol framing PASS; Live compositor pending |
| **WL-03** | **KDE Plasma / KWin** | `kscreen-doctor -j` discovery, `zwlr_layer_shell_v1` poster surface, layout switch, mirror check if `kscreen-doctor --help` lists `.mirror.`, verify `pointer_confinement = unsupported` | Unit parser PASS; Live compositor pending |
| **WL-04** | **GNOME / Mutter** | `org.gnome.Mutter.DisplayConfig` discovery + temporary `ApplyMonitorsConfig` extended/clone switch, verify `poster_surface = unsupported` & `pointer_confinement = unsupported` | Unit state conversion PASS; Live compositor pending |
| **WL-05** | **Cinnamon Wayland** | `wl_output` discovery, verify honest `unsupported`/`degraded` capabilities (no XWayland spoofing) | Unit PASS; Live compositor pending |

## 3. Windows 10 (build 14393+) & Windows 11

| ID | Test Case | Expected Result | Status |
|---|---|---|---|
| **WIN-01** | Run `perdeon displays --json` & `perdeon capabilities --json` as normal user (no UAC) on Win10 1607 (build 14393) and Win11 | Zero DLL loader error; all monitors listed with accurate pixel bounds, refresh rate, DPI scale, rotation; `system_tray = unsupported` | Cross-checked (`x86_64-pc-windows-gnu` GUI+headless); Physical pending |
| **WIN-02** | `perdeonw.exe daemon` -> Poster mode on secondary display | Console-free launch; borderless `WS_EX_NOACTIVATE` poster renders without stealing focus or appearing in Alt+Tab/taskbar | Cross-checked; Physical pending |
| **WIN-03** | `perdeon mode mirror` -> `perdeon mode poster` + forced error rollback | `SetDisplayConfig` switches CLONE/EXTEND cleanly without `WM_DISPLAYCHANGE` oscillation; snapshot restores on error or `perdeon quit` | Cross-checked; Physical pending |
| **WIN-04** | Pointer confinement (`ClipCursor`) + Alt+Tab + Lock/Unlock (`Win+L`) | Cursor stays confined to allowed monitor(s); `WM_WTSSESSION_CHANGE` & 250 ms re-assert recover cleanly; `ClipCursor(None)` releases on mirror/exit/logoff | Cross-checked; Physical pending |
| **WIN-05** | Multi-DPI (100% + 150%) & rotated secondary monitor | Dynamic Per-Monitor V2/V1 DPI renders crisp full-bleed poster with zero clipping | Cross-checked; Physical pending |
| **WIN-06** | Inno Setup installer + `HKCU\...\Run` (`perdeonw.exe`) login autostart + uninstall | Installs without UAC, starts at login without console window, uninstall preserves `%APPDATA%\Perdeon\config.toml` | Script verified; Physical pending |
| **WIN-07** | `perdeonw.exe` Settings GUI over Named Pipe IPC | Connects to running daemon with zero subprocesses, switches modes, saves & reloads | Cross-checked; Physical pending |
| **WIN-08** | Three monitors, one switched off in the Windows settings; also a docked laptop with a closed lid | Mirroring is refused with the name of the display, no screen flashes. Note whether Windows counts the closed panel as connected | Simulated displays PASS; Physical pending |
| **WIN-09** | Switch the poster monitor off and on, or let it drop out during sleep | The poster is back on its monitor, never on the primary | Simulated displays PASS; Physical pending |
| **WIN-10** | Mirror two of three displays in the Windows settings, start Perdeon, then quit it: once from poster mode, once from mirror mode | The partial mirror is back both times. After a restart of Windows it is still there if you quit from mirror mode (from poster mode it is a known limit) | Simulated displays PASS; Physical pending |

## 4. macOS 12+ (Apple Silicon `arm64` & Intel `x86_64`)

| ID | Test Case | Expected Result | Status |
|---|---|---|---|
| **MAC-01** | Universal `.app` / binary on Apple Silicon & Intel (`perdeon displays --json` & `perdeon capabilities --json`) | Retina displays (including mirrored secondaries via `CGGetOnlineDisplayList`) report accurate logical bounds, scale (`2.0`), refresh rate, rotation; capabilities honestly mark `poster_surface = degraded` and `sleep/lock/hotplug/tray = unsupported` | Cross-checked (`aarch64` + `x86_64` GUI+headless); Physical pending |
| **MAC-02** | CoreGraphics mirroring (`perdeon mode mirror` -> `poster`) without Accessibility/Screen Recording | Atomic session-scoped `CGConfigureDisplayMirrorOfDisplay` switches and restores extended origins with primary anchored at `(0,0)` | Cross-checked; Physical pending |
| **MAC-03** | Non-activating `NSPanel` poster curtain across Spaces & Mission Control (main-thread `.app` run) | Poster covers secondary Retina display including its desktop icons, stays visible across Spaces without stealing focus | Cross-checked; Physical pending |
| **MAC-04** | Standard pointer guard (no permission) vs strict guard (Accessibility) | Standard: the pointer comes straight back from the poster, does not tremble while it rests at the edge, and the Dock stays on the working display; Strict: the pointer does not get onto the poster at all | Cross-checked; Physical pending |
| **MAC-05** | `perdeon install-user` (`LaunchAgent`) + reboot + `perdeon uninstall-user` | Starts at login, preserves `~/Library/Application Support/Perdeon/config.toml` on uninstall | Cross-checked; Physical pending |
| **MAC-06** | Signing & notarization (once Apple Developer ID certificate is provisioned) | `codesign --verify --deep --strict` + `spctl -a -vv` pass cleanly on clean macOS install | Script ready (ad-hoc fallback); Dev ID cert pending |
