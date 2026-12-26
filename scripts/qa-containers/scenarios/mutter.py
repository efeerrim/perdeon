"""Reads and sets the monitor layout of a private GNOME session through Mutter's D-Bus API.

mutter.py layout
mutter.py apply CONNECTOR:X,Y[:SCALE[:TRANSFORM]]...   the first connector becomes the primary
"""

import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

NAME = "org.gnome.Mutter.DisplayConfig"
TEMPORARY = 1


def call(method, args=None):
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    return bus.call_sync(NAME, "/" + NAME.replace(".", "/"), NAME, method, args, None, 0, 5000, None).unpack()


def current_modes(monitors):
    modes = {}
    for (connector, *_), available, _ in monitors:
        current = [mode for mode in available if mode[6].get("is-current")]
        preferred = [mode for mode in available if mode[6].get("is-preferred")]
        modes[connector] = (current or preferred or available)[0]
    return modes


def main():
    serial, monitors, logical, _ = call("GetCurrentState")
    modes = current_modes(monitors)
    if sys.argv[1] == "layout":
        shown = {}
        for x, y, scale, transform, primary, members, _ in logical:
            names = sorted(member[0] for member in members)
            for name in names:
                shown[name] = (
                    f"{name} mode={modes[name][0]} pos={x},{y} scale={scale:g} transform={transform} "
                    f"primary={primary} group={'+'.join(names)}"
                )
        for name in sorted(modes):
            print(shown.get(name, f"{name} off"))
        return
    config = []
    for index, spec in enumerate(sys.argv[2:]):
        connector, position, scale, transform = (spec.split(":") + ["1", "0"])[:4]
        x, y = map(int, position.split(","))
        # Mutter accepts only its own fractional scales, so the closest one is used.
        members = connector.split("+")  # A+B mirrors
        exact = min(modes[members[0]][5], key=lambda value: abs(value - float(scale)))
        shown = [(name, modes[name][0], {}) for name in members]
        config.append((x, y, exact, int(transform), index == 0, shown))
    call("ApplyMonitorsConfig", GLib.Variant("(uua(iiduba(ssa{sv}))a{sv})", (serial, TEMPORARY, config, {})))


main()
