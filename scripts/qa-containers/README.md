# Live display server scenarios

These scenarios run a real Perdeon binary against real display servers in throwaway containers:
several virtual outputs, software rendering, a synthetic four-colour poster. They check what the
compositor shows and reports, not what Perdeon says about itself.

They are not hardware tests. Panels, cables, GPU drivers, sleep, screen lock and the tray of a full
desktop session need the test kit on a real machine (`scripts/qa/README.md`).

```sh
packaging/linux/build-glibc-compat.sh            # or any build that runs on Debian 13
scripts/qa-containers/run.sh --perdeon PATH sway
scripts/qa-containers/run.sh --perdeon PATH --out /tmp/evidence all
scripts/qa-containers/run.sh --perdeon PATH --qa PERDEON_QA --rescue scripts/rescue/perdeon-rescue.sh xorg
```

Requirements: Docker with BuildKit, about 15 GB for all images and network access while they are
built. Exit code: 0 all checks passed, 1 a check failed, 2 usage.

## Targets

| Target | Display server | Evidence |
| --- | --- | --- |
| `xorg`, `xorg-xfwm4`, `xorg-muffin` | Xorg with the dummy driver and Openbox, Xfwm4 or Muffin | root window pixels, `xrandr`, `xwininfo`, pointer moved with `xdotool` |
| `sway`, `sway-arch` | Sway, headless backend | `grim`, `swaymsg` |
| `labwc`, `labwc-arch` | labwc, headless backend | `grim`, `wlr-randr` |
| `weston` | Weston without layer-shell and output management: the baseline for unsupported features | `wayland-info` |
| `kwin`, `kwin-arch` | KWin with two outputs | `kscreen-doctor`; pixels where nested KWin draws without a GPU, otherwise KWin's own window list |
| `gnome`, `gnome-arch` | GNOME Shell with two virtual monitors, no extension | Mutter's `DisplayConfig`, GNOME Shell screenshots |
| `gnome-extension`, `gnome-arch-extension` | the same with `contrib/gnome-shell-extension` | the same |

Plain targets use Debian 13, `-arch` targets the newest upstream releases at the time the image is
built. Rebuild those now and then (`docker build --pull --no-cache --target arch-base .`):
compositor interfaces change without notice.

Hyprland has no target. It refuses to start without read-write access to a GPU render node, and
the scenarios never get a host device.

## Cases

Discovery, poster pixels, protection, mirroring and exact return, reload, changed resolution, scale
and rotation, unplugged outputs, a second daemon, quit, SIGTERM, `kill -9`, secondary outputs on the
left and at negative coordinates, death of the display server. Xorg adds pointer barriers, window
evacuation, three outputs, switched-off outputs and daemon starts during login.

Expected behaviour comes from `docs/PLATFORM_MATRIX.md`. A failed check is a finding about Perdeon
or about the matrix; read its evidence before changing the check.

Each target writes to its own directory below `--out`:

- `results.tsv`: case, verdict, check, detail
- `layout-*.txt`: native layout before and after, normalised for comparison
- `*.png`: screenshots of the synthetic scene
- `daemon-*.log`, `capabilities.json`, `displays.json`, `run.log`

## Isolation

A container gets no network, no capabilities, no host devices and no host sockets. It runs as the
calling user, sees the repository scripts read-only, writes only to its evidence directory and is
removed afterwards. `drop-capabilities.sh` strips the file capabilities that KWin, GNOME Shell and
Sway carry for real-time scheduling, because such files cannot be executed in this setup.

Remove the images with `docker image prune --all --filter label=perdeon.qa-containers=1`.
