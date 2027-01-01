# Known Limitations of 0.4.0-beta.1

[Türkçe](KNOWN_LIMITATIONS.tr.md) · What each system can do is in the [platform matrix](PLATFORM_MATRIX.md).

## All systems

- The packages are not signed by Microsoft or Apple. Windows and macOS warn before the first start;
  [Installation](INSTALLATION.md#before-the-first-start) says what to do.
- Update checks need the system curl. Direct downloads require GitHub asset digests and SHA256SUMS.txt.
  Installation is manual. For managed installations, update with the package manager.
- The two moving presets need no extra tools. Personal videos require FFmpeg and ffprobe, with ffplay for sound.
  A file's codecs and the graphics driver determine acceleration. Output frames are limited to 4K.
- The poster belongs to the running service. A forced exit can expose the desktop immediately. After a crash
  and a desk change with no primary marker, the same port may lead to a projector. Perdeon prefers to cover
  the external screen. Check the main screen before sharing or choose it explicitly.
- Screen readers do not see the window yet. The keyboard works everywhere.
- After a crash while the screen is shared, the screens can stay mirrored until Perdeon starts again.

## Linux Wayland

- The pointer cannot be kept off the poster screen. Wayland does not allow it.
- GNOME shows the poster only with the included extension. It displays a still frame for moving posters.
- KDE Plasma shares the screen only in versions whose `kscreen-doctor` can mirror (6.8.4 can, 6.3.6 cannot).
- Sway and similar desktops show the poster but cannot share the screen. Hyprland can do both.
- Cinnamon on Wayland can do neither. Use its X11 session.

## Windows

- Sharing works only with all connected screens at once. It is refused while one of them is switched off or is not a poster screen.
- Windows does not start Perdeon again after a crash. `Windows + P`, then *Extend*, ends a mirror by hand.
- If a TV is switched off before sharing ends, Windows can mirror again when the TV is back on.

## macOS

- The pointer can briefly appear on the poster. The stricter guard in Advanced settings needs Accessibility.
  macOS may ask for permission again when an ad hoc build is replaced. Display control uses CoreGraphics.
  Perdeon does not record your screen.
- With the poster screen arranged below yours, macOS moves the Dock there, behind the poster. Arrange it beside or above.
- Checking running applications for triggers has an idle cost. Moving posters also use processor time.
- Sharing the screen has not been tried on a Mac with two real screens.

Rarer cases are in the [changelog](../CHANGELOG.md#known-limits) and the [backlog](BACKLOG.md).
