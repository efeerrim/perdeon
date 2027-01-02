# Platform Support & Capability Matrix

Perdeon queries runtime capabilities on every launch (`perdeon capabilities --json` or GUI **Capabilities** tab) and never claims unsupported features work.

**Status of 0.4.0-beta.1:** Linux X11 Beta, Linux Wayland Beta, Windows 11 Beta. Windows 10, macOS on Apple Silicon and
macOS on Intel Experimental. *Supported* below says what the program can do on a system, not how well it was tested. What
does not work is in the [known limitations](KNOWN_LIMITATIONS.md).

The seven presets and update preferences are shared by all desktop builds with the GUI. X11, Wayland layer shell,
AppKit and Win32 update the existing curtain in place. GNOME Wayland supports moving posters with the
bundled Curtain Bridge 1.4 through anonymous, sealed frame buffers. Older bridges show a still frame.
Media tools ship with direct downloads. Linux package managers resolve them as dependencies.
The crash watchdog runs on all desktop backends. X11 and GNOME 1.4 have extra strict-mode cover
during handoff. See [failure boundaries](PRIVACY_AND_SECURITY.md#5-video-and-failure-boundaries).
The settings window displays release notifications on all platforms. Linux also uses desktop notifications,
Windows a tray notification and macOS a menu-bar indicator. Package managers retain control of installation.

## 1. Verification Legend

- **Verified (Virtual X11):** Executed end-to-end on this Linux x86_64 host under `Xvfb` + `dbus-run-session` + automated integration tests.
- **Live (Virtual Compositor):** The release binary ran against the real compositor in a container with virtual outputs, checked through screenshots and the compositor's own tools (section 3). **No physical monitor, cable or desktop login was involved.**
- **Unit / Protocol Tested:** Parsers, IPC framing, geometry/barrier planners, state machine, and capability classification verified by automated Rust tests.
- **Cross-Compile Checked:** Verified cleanly with `cargo check --workspace` (both headless and GUI) for the target triple from Linux — **not equivalent to physical hardware testing**.
- **Native CI:** Built, tested and started on GitHub's machines with that system, the test kit and the rescue tool included. They have **one virtual display**, so mirroring, posters on a second display and recovery after a crash in a mirror are not covered. The rescue tool changed the resolution and put it back on Windows and on Apple Silicon; the display of the Intel Mac offers only one resolution, so there it was not executed.
- **Pending Physical Hardware:** Requires real OS/compositor hardware verification (see [`MANUAL_HARDWARE_TEST_MATRIX.md`](MANUAL_HARDWARE_TEST_MATRIX.md)).

## 2. Operating System & Compositor Matrix

| Capability | Linux X11 (Cinnamon, KDE X11, GNOME X11, XFCE, MATE, WMs) | Wayland: wlroots / Hyprland | Wayland: Sway / Generic wlroots | Wayland: KDE Plasma / KWin | Wayland: GNOME Mutter | Wayland: Cinnamon / Generic | Windows 10 (1607+, build 14393) & 11 | macOS 12+ (Apple Silicon & Intel) |
|---|---|---|---|---|---|---|---|---|
| **Monitor discovery & topology** | **Supported** (`RandR 1.5`) | **Supported** (Hyprland IPC / `zwlr_output_management_v1`) | **Supported** (Sway IPC / `zwlr_output_management_v1`) | **Supported** (`kscreen-doctor`; without it only `wl_output`, and then `general.primary` or `poster_outputs` must be set) | **Supported** (`org.gnome.Mutter.DisplayConfig`) | **Degraded** (`wl_output` v4 enumeration only) | **Supported** (`EnumDisplayMonitors` + `QueryDisplayConfig`) | **Supported** (`CGGetOnlineDisplayList` + `CGDisplayBounds`) |
| **Extended layout switch** | **Supported** (`RandR` + full rollback) | **Supported** (Hyprland IPC / `zwlr_output_management_v1`) | **Supported** (Sway IPC / `zwlr_output_management_v1`) | **Supported** (`kscreen-doctor`) | **Supported** (`ApplyMonitorsConfig`, temporary `method=1`) | **Unsupported** (no output-mgmt protocol) | **Supported** (`SetDisplayConfig` + snapshot rollback) | **Supported** (`CGConfigureDisplayOrigin` session tx, primary anchored at `0,0`) |
| **Dynamic mirroring** | **Supported** (`RandR` clone) | **Supported** (Hyprland IPC: `eval hl.monitor(...)`, or `keyword monitor` on older versions) | **Unsupported** (Sway/wlr protocol lacks clone mode) | **Degraded** if `kscreen-doctor --help` lists `.mirror.` (6.8.4 does), otherwise **Unsupported** (6.3.6) | **Supported** (Mutter logical clone group + common mode) | **Unsupported** | **Supported** (`SDC_TOPOLOGY_CLONE` + rollback; all connected displays at once, refused if one is switched off or not in `poster_outputs`) | **Supported** (`CGConfigureDisplayMirrorOfDisplay`) |
| **Poster curtain surface** | **Supported** (`ewmh-below` / `strict-above` / `override`) | **Supported** (`zwlr_layer_shell_v1` + `wl_shm`) | **Supported** (`zwlr_layer_shell_v1` + `wl_shm`) | **Supported** (`zwlr_layer_shell_v1` + `wl_shm`) | **Optional Extension** (`Unsupported` vanilla; `Supported` via `perdeon-curtain@perdeon.dev`, run on GNOME 48.7 and 51.2) | **Unsupported** (Muffin lacks `zwlr_layer_shell_v1`) | **Supported** (`WS_EX_NOACTIVATE` borderless Win32) | **Supported** (Non-activating `NSPanel` on main-thread `NSApplication` Accessory loop) |
| **Strict layer above windows** | **Supported** (advisory X11 `ABOVE` + guard + evacuation) | **Supported** (`Layer::Top` / `Overlay`) | **Supported** (`Layer::Top` / `Overlay`) | **Supported** (`Layer::Top` / `Overlay`) | **Optional Extension** (`Supported` when GNOME ext active; `Unsupported` vanilla) | **Unsupported** | **Supported** (`HWND_TOPMOST` / `HWND_BOTTOM`) | **Supported** (one level below the screen saver; `standard` lies just above the desktop icons) |
| **Global pointer confinement** | **Supported** (`XFixes 5` one-way + `EnterNotify` + poll) | **Unsupported** (Wayland security model) | **Unsupported** (Wayland security model) | **Unsupported** (Wayland security model) | **Unsupported** (Wayland security model) | **Unsupported** (Wayland security model) | **Supported** (`ClipCursor` + 250 ms re-assert; non-contiguous falls back to primary) | **Supported** (puts the pointer back within milliseconds, no permission); strict `CGEventTap` clamp is optional and **permission-gated** (Accessibility) |
| **User-scoped process triggers** | **Supported** (`/proc` UID-filtered delta scan) | **Supported** (`/proc` UID-filtered) | **Supported** (`/proc` UID-filtered) | **Supported** (`/proc` UID-filtered) | **Supported** (`/proc` UID-filtered) | **Supported** (`/proc` UID-filtered) | **Supported** (`CreateToolhelp32Snapshot` session-filtered) | **Supported** (`libproc` UID-filtered process scan) |
| **Sleep / wake / lock events** | **Supported** (`systemd-logind` + Freedesktop/GNOME/Cinnamon ScreenSaver + monotonic) | **Supported** (`systemd-logind` + ScreenSaver) | **Supported** (`systemd-logind` + ScreenSaver) | **Supported** (`systemd-logind` + ScreenSaver) | **Supported** (`systemd-logind` + GNOME ScreenSaver) | **Supported** (`systemd-logind` + ScreenSaver) | **Supported** (`WM_POWERBROADCAST` + `WTSRegisterSessionNotification`) | **Supported** (`NSWorkspace` sleep/wake + `NSDistributedNotificationCenter` lock/unlock) |
| **Monitor hotplug events** | **Supported** (`RandR` events) | **Degraded** (2 s topology polling) | **Degraded** (2 s topology polling) | **Degraded** (2 s topology polling) | **Degraded** (2 s topology polling) | **Degraded** (2 s topology polling) | **Supported** (`WM_DISPLAYCHANGE`) | **Supported** (`CGDisplayRegisterReconfigurationCallback`) |
| **System tray / menu bar** | **Supported** (`--features tray` / Cinnamon applet) | **Degraded** (`--features tray` + SNI bar) | **Degraded** (`--features tray` + SNI bar) | **Supported** (`--features tray` SNI) | **Degraded** (`--features tray` + AppIndicator ext) | **Degraded** (`--features tray`) | **Supported** (`Shell_NotifyIconW` + `TaskbarCreated` recovery) | **Supported** (`NSStatusItem` menu bar) |
| **Local IPC / CLI / MCP / GUI** | **Supported** (Unix socket + D-Bus) | **Supported** (Unix socket + D-Bus) | **Supported** (Unix socket + D-Bus) | **Supported** (Unix socket + D-Bus) | **Supported** (Unix socket + D-Bus) | **Supported** (Unix socket + D-Bus) | **Supported** (Local Named Pipe; `perdeon.exe` + `perdeonw.exe`) | **Supported** (Unix socket `0600`) |
| **Autostart (no admin)** | **Supported** (`systemd --user`) | **Supported** (`systemd --user`) | **Supported** (`systemd --user`) | **Supported** (`systemd --user`) | **Supported** (`systemd --user`) | **Supported** (`systemd --user`) | **Supported** (`HKCU\...\Run` via `perdeonw.exe`) | **Supported** (`~/Library/LaunchAgents`) |
| **Current verification status** | **Verified (Virtual X11 + QA Runner) + Unit Tested** | **Live (Virtual Compositor)**, nested, one-off; Physical Pending | **Live (Virtual Compositor)**; Physical Pending | **Live (Virtual Compositor)**; Physical Pending | **Live (Virtual Compositor)**; Physical Pending | **Unit Tested**; Cinnamon Wayland was not run | **Native CI (Windows Server 2022, 2025; Windows 11 on ARM), one display + Unit Tested; Physical Pending** | **Native CI (macOS 15 on Apple Silicon and Intel), one display + Unit Tested; Physical Pending** |

## 3. Live Wayland Runs

Run on 25 December 2026 with `scripts/qa-containers/run.sh`: headless compositors, two virtual outputs, software rendering. The cases are discovery, poster pixels, mirroring and exact return (also of scale and rotation), changed artwork, resolution, scale and rotation, an output that disappears and returns, quit, SIGTERM, `kill -9`, secondary outputs on the left, and the death of the compositor.

| Compositor | Versions run | Poster | Mirroring | Evidence and limits |
|---|---|---|---|---|
| Sway | 1.10.1, 1.12 | Yes | Refused (no protocol) | Screenshots |
| labwc (generic `zwlr_output_management_v1`) | 0.8.3, 0.20.3 | Yes | Refused (no protocol) | Screenshots |
| KDE KWin | 6.3.6 | Yes | Refused (`kscreen-doctor` cannot do it) | Screenshots; KWin's window list for the rotated output, which nested KWin does not draw |
| KDE KWin | 6.8.4 | Yes | Yes | KWin's window list, no pixels |
| GNOME Shell without the extension | 48.7, 51.2 | Refused | Yes | Screenshots, `DisplayConfig` |
| GNOME Shell with bridge 1.4 | 46.0 | Yes, including video | Untested in this run | Two virtual Wayland outputs, software rendering, sampled pixels and crash recovery |
| GNOME Shell with the earlier extension | 48.7, 51.2 | Static | Yes | Screenshots, `DisplayConfig` |
| Hyprland | 0.57.2 | Yes | Yes | Screenshots; one-off run nested in KWin on a GPU render node, not part of `scripts/qa-containers` |
| Weston | 14.0.2 | Refused | Refused | Shows that missing protocols are reported, not hidden |

**Not run:** KDE Plasma 5.27, Hyprland versions with the older configuration format (their requests are only tested against an imitation), GNOME 45, 47, 49 and 50, Cinnamon Wayland, river, Wayfire, niri, and every physical monitor. Color mode, RGB range and underscanning of GNOME monitors are repeated in every layout change, but virtual monitors do not have them, so only unit tests cover that.

**Known limits:**

- Sway, Hyprland and other wlroots compositors have no primary output. Perdeon takes the output at `0,0` when it starts and keeps it by name; set `general.primary` if that is the wrong one.
- KWin saves every layout itself. If Perdeon is killed while mirroring, the mirror outlives the session, until Perdeon starts again or the outputs are separated in the display settings.
- GNOME mirrors only monitors with a common resolution, and not a poster monitor that sits between two others. Perdeon says so and leaves the layout alone.
- GNOME Shell switches extensions off while the screen is locked, so the poster disappears then and returns after unlocking.
- GNOME brings back a mirror you had set up yourself when Perdeon quits, but not its refresh rate.
- Hyprland reports variable refresh rate only as on or off, and Perdeon does not repeat luminance limits, so a rule with other values is simplified after mirroring. It is back after `hyprctl reload`.
- All Wayland sessions notice layout changes within about two seconds.

## 4. Platform Minimum Version Notes

- **Windows:** Windows 10 Version 1607 (build `14393`) and Windows 11. All statically imported Win32 APIs exist on build `14393+` (Windows 8.1/10 1607); `SetProcessDpiAwarenessContext` (1703+) is resolved dynamically via `GetProcAddress` with clean fallback to `SetProcessDpiAwareness` and `SetProcessDPIAware`.
- **macOS:** macOS 12.0 Monterey or later on both Apple Silicon (`aarch64-apple-darwin`) and Intel (`x86_64-apple-darwin`). Screen Recording permission is **never** required. `perdeon daemon` runs `NSApplication` (`Accessory` policy — no Dock icon) directly on the OS main thread while Tokio executes on a worker thread, enabling native `NSPanel` posters, `NSStatusItem` menu bar controls, `NSWorkspace` sleep/wake, distributed screen lock/unlock, `CGDisplayRegisterReconfigurationCallback`, and pointer confinement: by default the pointer is put back without a permission, optionally a `CGEventTap` holds it (Accessibility).
- **Linux:** Release builds target **GLIBC `2.31+`** via Debian 11 (`bullseye`) container infrastructure ([`packaging/linux/Dockerfile.glibc231`](../packaging/linux/Dockerfile.glibc231)), covering **Debian 11/12/13**, **Ubuntu 20.04/22.04/24.04**, **Linux Mint 20.x/21.x/22.x**, Fedora, openSUSE, and Arch. Cinnamon Wayland (experimental Muffin session) lacks `zwlr_layer_shell_v1` and `zwlr_output_management_v1`; Perdeon keeps Cinnamon Wayland honestly reported as unsupported/degraded rather than using fragile internal hacks. Flatpak/Snap sandboxes are intentionally not prioritized because desktop sandboxes restrict global output layout changes and `/proc` process inspection.
