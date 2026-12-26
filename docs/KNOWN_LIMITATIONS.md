# Known Limitations of 0.3.0-beta.2

[Türkçe](KNOWN_LIMITATIONS.tr.md) · What each system can do is in the [platform matrix](PLATFORM_MATRIX.md).

## All systems

- The packages are not signed by Microsoft or Apple. Windows and macOS warn before the first start;
  [Installation](INSTALLATION.md#before-the-first-start) says what to do.
- Perdeon does not update itself.
- Screen readers do not see the window yet. The keyboard works everywhere.
- After a crash while the screen is shared, the screens can stay mirrored until Perdeon starts again.

## Linux Wayland

- The pointer cannot be kept off the poster screen. Wayland does not allow it.
- GNOME shows the poster only with the included extension.
- KDE Plasma shares the screen only in versions whose `kscreen-doctor` can mirror (6.8.4 can, 6.3.6 cannot).
- Sway and similar desktops show the poster but cannot share the screen. Hyprland can do both.
- Cinnamon on Wayland can do neither. Use its X11 session.

## Windows

- Sharing works only with all connected screens at once. It is refused while one of them is switched off or is not a poster screen.
- Windows does not start Perdeon again after a crash. `Windows + P`, then *Extend*, ends a mirror by hand.
- If a TV is switched off before sharing ends, Windows can mirror again when the TV is back on.

## macOS

- The pointer can show up on the poster for a moment before it is put back. A stricter guard is in the advanced
  settings and needs a permission, which macOS forgets with every update of Perdeon.
- With the poster screen arranged below yours, macOS moves the Dock there, behind the poster. Arrange it beside or above.
- The service uses about 2 to 3% of one processor core all the time.
- Sharing the screen has not been tried on a Mac with two real screens.

Rarer cases are in the [changelog](../CHANGELOG.md#known-limits) and the [backlog](BACKLOG.md).
