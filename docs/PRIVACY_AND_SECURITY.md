# Perdeon — Privacy & Security Model

Perdeon is designed to prevent accidental display exposure on secondary monitors and keep automation predictable and local-only. It never misrepresents OS-level windowing capabilities as cryptographic or kernel security boundaries.

## 1. Curtain Modes: Standard vs. Strict

Perdeon defines two explicit curtain protection modes (`[poster].protection_mode`):

### `standard` (legacy configuration default)
- **Intent:** Replace a secondary monitor's visual appearance cleanly (welcome signage, reception poster, studio backdrop) without modifying the desktop wallpaper or fighting normal windows that the user deliberately places on that monitor.
- **Linux X11 (`ewmh-below`):** Uses `_NET_WM_STATE_BELOW`, `_NET_WM_STATE_SKIP_TASKBAR`, `_NET_WM_STATE_SKIP_PAGER`, `_NET_WM_STATE_STICKY`, `WM_HINTS.input = 0`, and `_MOTIF_WM_HINTS` borderless flags. Sits strictly above desktop wallpaper/icons and strictly below normal windows and panels.
- **Limitations:** Normal application windows, dialogs, notifications, keyboard shortcuts (e.g. `Super+Shift+Right`), or apps remembering prior secondary-screen coordinates can appear on top of the poster.

### `strict` (Accidental-Exposure Curtain)
- **Intent:** Keep the secondary display covered even if an application opens a dialog, remembers a previous secondary-monitor position, or a user accidentally triggers a window-move shortcut.
- **Linux X11 (`strict` / `strict-above`):**
  - Uses `_NET_WM_STATE_ABOVE` (or `override` + `StackMode::ABOVE`) so the poster remains stacked above normal windows.
  - Subscribes to root `SUBSTRUCTURE_NOTIFY` events: when a foreign managed window is mapped or moved onto a poster display, Perdeon re-raises the poster window and (when `evacuate_windows = true`, default in `strict`) moves normal/dialog windows centered on a poster display back onto the primary monitor.
  - Immediately maps a solid `background_color` curtain on Mirror → Poster transitions before offloading 4K Lanczos3 image decoding to a background worker thread so underlying desktop content does not flash during transitions.
  - Subscribes poster surfaces to `EnterNotify` so touchscreens, graphics tablets, and absolute pointer warps onto a poster monitor immediately clamp the cursor back to allowed displays at 0% idle CPU.
- **Wayland (wlroots / KDE KWin):** Uses `zwlr_layer_shell_v1` `Top` or `Overlay` layer per output (`Background`/`Bottom` in `standard`).
- **Windows 10/11:** Uses `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` borderless native window (`HWND_TOPMOST` in `strict`, `HWND_BOTTOM` in `standard`).
- **macOS:** Uses non-activating borderless `NSPanel` (just below `NSScreenSaverWindowLevel` in `strict`, which covers windows, the Dock, the menu bar and notifications; just above the desktop icons in `standard`).

## 2. Explicit Threat-Model Boundaries (Honesty Guarantee)

- **X11 is NOT a security boundary:** On X11, any application sharing the same `$DISPLAY` can query the root window pixels, capture screenshots, map an `override-redirect` window above Perdeon, or issue `XTest` / `WarpPointer` calls. Perdeon's `strict` mode and one-way `XFixes` pointer barriers are **accidental-exposure protections**, not adversarial isolation.
- **Wayland security model:** Wayland compositors intentionally prevent ordinary clients from observing or warping global pointer coordinates or moving other clients' windows. Perdeon **never** tries to bypass compositor security, request root privileges, or claim XWayland as native Wayland. Unsupported controls are explicitly reported via `get_capabilities` as `unsupported` or `degraded`.
- **Pointer confinement is one-way:** XFixes barriers always allow motion *back* toward allowed displays so a cursor moved onto a poster display by touch/tablet/hotplug can never be trapped. On 3+ monitor desks, default `pointer_policy = "block_poster_outputs"` only seals poster displays and leaves all non-poster working monitors freely accessible.
- **macOS pointer guard:** The standard guard only learns *that* the mouse moved and then reads where the pointer is; clicks and keys are not looked at, and nothing is stored. Only the strict guard, which the user has to choose, installs an event tap and needs Accessibility.

## 3. Multi-User & Process Trigger Hygiene

- By default (`triggers.match_current_user_only = true`), Linux `/proc` trigger scanning filters processes by the current effective UID so another user's session on a multi-user host cannot trigger screen mirroring.
- Automation policy (`triggers.policy`) supports `auto` (default), `confirm` (reports `pending_mirror_confirmation` without mirroring until the user explicitly switches), and `disabled`.
- Subprocesses (e.g. Cinnamon applet launching `perdeon settings`) use argv arrays (`GLib.spawn_async`), never shell string interpolation.

## 4. Local-Only Control & MCP Security

- Display control, the gallery and playback work offline. Perdeon has no accounts or telemetry.
- Local IPC (Unix domain socket with `0600` user-only permissions on Linux/macOS, user-scoped Named Pipe on Windows, and user session D-Bus on Linux) accepts connections only from the current user session.
- The optional MCP server (`perdeon mcp`) uses `stdio` transport by default, binds to no network interface, exposes **only** typed Perdeon control operations through the shared Control API, and provides **no** arbitrary shell execution or unrestricted filesystem read/write tools.
- Agents using CLI or MCP are subject to the same validation, dry-run, diff, atomic backup, and rollback safeguards as human users.

## 5. Video and failure boundaries

The decoder reads a local regular file and sends raw frames to the existing poster surface. Use trusted media
and up-to-date tools on an absolute PATH. Perdeon chooses the container explicitly, permits only the file protocol
and disables external QuickTime references. Do not select files on network mounts if your media must stay offline.
Playback starts muted on source changes. The single audio sink receives a bounded lead over the video clock.
Children used for media and releases are excluded from process triggers. External programs with those names
can still trigger a configured rule.

The daemon keeps an opaque curtain when a decoder fails. It stops playback on mirror, sleep and lock transitions.
A killed daemon loses its windows immediately and can leave the desktop visible. If it dies during sharing, the
display server may keep mirroring until recovery. After a crash and a change of desk, a connector name alone
cannot identify a monitor. Check the main display before sharing, especially when Perdeon flags an ambiguous
choice. Use the operating system lock or disconnect the audience display when exposure would be unsafe.

## 6. Optional release checks

Desktop builds contact the [GitHub Releases API](https://docs.github.com/en/rest/releases/releases) for
`efeerrim/perdeon` when you check manually or enable automatic checks. Downloads use GitHub and its HTTPS
release asset hosts. The service receives normal connection data such as the IP address, user agent and requested
asset. Requests contain no poster, settings file, screen capture, process list or account token from Perdeon.
Consent is local to the user state directory and independent of imported configuration and MCP patches.

The client limits transfer time and size, restricts redirects, requires exact repository, tag and asset URLs,
and compares the SHA-256 and length of the checksum list and package with the API. It also checks the package
against the list and rechecks it before revealing the download folder. A successful result trusts GitHub,
the system TLS trust store, the repository and the local user account. The two hashes have the same publisher.
If the publisher or account is compromised, these checks cannot prove independent authorship.

The checker never runs installers, terminates the daemon or restarts Perdeon. The display can become visible
when the user quits to install. Finish sharing first. The OS may still display notifications from other programs.
See [packaging](PACKAGING.md) for additional provenance checks.
