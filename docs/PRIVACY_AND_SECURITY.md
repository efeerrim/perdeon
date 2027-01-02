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
  - Requests an opaque curtain during the transition from mirror to poster, before decoding the image. Display reconfiguration and compositor timing can still expose frames.
  - Uses `EnterNotify` events to bring the pointer back after a touch, tablet event or absolute warp onto a poster.
- **Wayland (wlroots / KDE KWin):** Uses `zwlr_layer_shell_v1` `Top` or `Overlay` layer per output (`Background`/`Bottom` in `standard`).
- **Windows 10/11:** Uses `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` borderless native window (`HWND_TOPMOST` in `strict`, `HWND_BOTTOM` in `standard`).
- **macOS:** Uses a non-activating borderless `NSPanel` just below `NSScreenSaverWindowLevel` in `strict` and above desktop icons in `standard`. System windows, notifications and changes of Space can still expose information.

## 2. What the poster can protect

The status indicator reports the selected mode. It cannot verify the pixels a viewer sees. A poster does
not lock the desktop or control what another app records. Mirroring shares every visible window and alert.
For a confidential task, stop sharing and disconnect the audience display. Check it again after waking,
reconnecting, changing the layout or updating. A clean quit intentionally removes the curtain.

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

The decoder reads a local regular file and sends raw frames to the poster surface. Use trusted media.
Perdeon selects the container, allows only the file protocol for the input and disables external QuickTime
references. A network mount can still transfer data. Direct desktop packages carry private tools and
distribution packages use system tools. Keep these up to date. Playback starts muted on source changes.
Perdeon excludes its own media and release helpers from process triggers. External programs with those names
can still trigger a configured rule.

A decoder failure leaves the opaque poster in place. Mirror, sleep and lock transitions stop playback.
The GNOME bridge accepts a bounded stream of sealed frame buffers over the session bus for the current
owner and poster generation. It can drop frames under load. Older extensions retain a static fallback.

A separate, unprivileged process waits on a private pipe. It receives window IDs and rectangles, never
the media or its path. After an armed, unexpected EOF it attempts to become the daemon with the same
state and exclusive lock. It requests manual poster mode and attempts to restore the saved layout.
A clean quit disarms it. Rapid crashes are limited to three consecutive takeovers.

- On strict X11, a second X client places a black window immediately underneath each curtain.
  It may be obscured, fail to map or be stale during layout changes. It cannot cover a dead X server.
- On strict GNOME, a live extension can retain black covers for up to two seconds after the bus owner
  disappears. This depends on the compositor and extension remaining alive.
- On other Wayland compositors, Windows and macOS the watchdog provides restart and recovery only.
  [Wayland](https://wayland.freedesktop.org/docs/book/Protocol.html) and native windows are session resources.
  [Job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects),
  [service control groups](https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html)
  or session termination can remove both processes.

A hang with an open pipe cannot trigger EOF. No mechanism guarantees zero exposed frames, prevents
other programs from capturing content, or stops hardware mirroring before recovery. Use the OS lock or
disconnect the audience display if exposure would be unsafe. On Linux a reliable EDID can help distinguish
an external primary from a replacement on the same connector. The saved docked state contains a digest,
never the raw serial. Missing or cloned identities may require manual review before sharing.

## 6. Optional release checks

Desktop builds contact the [GitHub Releases API](https://docs.github.com/en/rest/releases/releases) for
`efeerrim/perdeon` when you check manually or enable automatic checks. Downloads use GitHub and its HTTPS
release asset hosts. The service receives normal connection data such as the IP address, user agent and requested
asset. Requests contain no poster, settings file, screen capture, process list or account token from Perdeon.
Consent is local to the user state directory and independent of imported configuration and MCP patches.

The client limits transfer time and size, restricts redirects, requires exact repository, tag and asset URLs,
and verifies lengths and SHA-256 digests supplied by the API. Before accepting a download, it also verifies
the [developer's detached signature](PACKAGING.md#developer-signature) on the checksum list against the
public key embedded at build time. The authenticated comment binds the release version, the manifest binds
the file name and bytes, and cached downloads are rechecked. A missing key or proof blocks downloads.
Release metadata and notes are still hosted by GitHub. This cannot protect a compromised signing key,
untrusted initial installation or local account, or guarantee that a server advertises the latest version.

The checker never runs installers, terminates the daemon or restarts Perdeon. The display can become visible
when the user quits to install. Finish sharing first. The OS may still display notifications from other programs.
See [packaging](PACKAGING.md) for additional provenance checks.
