# Perdeon Curtain Bridge (Optional GNOME Shell Extension)

GNOME Mutter intentionally does not implement `zwlr_layer_shell_v1`. Perdeon never fakes Wayland parity or bypasses compositor security.

If you want secondary display poster curtains on **GNOME Wayland (GNOME Shell 45–51)**, you can optionally install this small user-session GNOME Shell extension. Perdeon automatically detects it at runtime (`perdeon capabilities --json` switches `poster_surface` from `unsupported` to `supported` via `gnome-shell-extension`).

> **Scope note:** Global pointer confinement remains `unsupported` on GNOME Wayland by compositor design. This extension provides non-focusing poster curtain surfaces only.

## Tested Versions

GNOME Shell **46.0** ran bridge 1.4 with two virtual monitors and software rendering. A local
video and both animated presets changed the secondary pixels. Pausing held the image. Earlier
static and mirroring tests used 48.7 and 51.2. Moving posters still need verification on those
versions and on physical monitors.

## What It Does

- Shows one curtain per connector and keeps it on its monitor when the layout or the scale changes.
- Removes a curtain when its monitor is unplugged, switched off or mirrored onto the primary one.
- Receives video frames as sealed memory files on the session bus. The sender must own the curtain
  and present the active stream token. Older bridges show a still frame.
- Clears the owner's curtains on clean exit. On an unexpected disconnect a strict secondary curtain
  stays black until handoff or a two-second timeout. If recovery takes longer the desktop can appear.
- Keeps the curtains of several Perdeon daemons apart: each one sees and removes only its own.
- GNOME Shell switches extensions off while the screen is locked. The curtains disappear then and return after unlocking.

## Install (User Scope, No Root Required)

```bash
EXT_DIR="$HOME/.local/share/gnome-shell/extensions/perdeon-curtain@perdeon.dev"
mkdir -p "$EXT_DIR"
cp metadata.json extension.js "$EXT_DIR/"
```

Log out and log back in (required by GNOME Wayland to discover new extensions), then enable it:

```bash
gnome-extensions enable perdeon-curtain@perdeon.dev
perdeon --json capabilities
```

## Uninstall

```bash
gnome-extensions disable perdeon-curtain@perdeon.dev
rm -rf "$HOME/.local/share/gnome-shell/extensions/perdeon-curtain@perdeon.dev"
```

## Update

Copy both files again, then log out and log back in: GNOME Shell keeps the old code loaded until then.

Posters still appear with an older version. The daemon mentions it in its log, and `perdeon --json capabilities` shows `poster_surface` as `degraded` with the version in use. Before 1.3, a maximized window could stay behind a strict poster after sharing. Before 1.2, two running daemons removed each other's curtains.
