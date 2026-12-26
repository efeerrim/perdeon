#!/usr/bin/env bash
# perdeon-rescue.sh - independent display rescue for Perdeon test runs (Linux and macOS).
#
# Records the native display layout before a test and puts it back afterwards using only what the
# operating system ships. It never calls the perdeon binary: it is the oracle Perdeon is judged
# against, and it has to work when Perdeon is broken, hung or already dead.
#
# Mechanisms
#   X11        xrandr
#   Hyprland   hyprctl              Sway            swaymsg
#   KDE        kscreen-doctor       GNOME/Mutter    gdbus, DisplayConfig "temporary" method only
#   wlroots    wlr-randr            macOS           osascript (JXA) -> CoreGraphics
# xrandr is never used in a Wayland session: XWayland accepts the calls and changes nothing.
#
# macOS reasoning
#   Perdeon completes every CoreGraphics transaction with kCGConfigureForSession, so the user's
#   permanent display configuration on disk is never touched. CGRestorePermanentDisplayConfiguration()
#   therefore brings the original layout back, and so does logging out. This script uses the same
#   session scope and never writes a permanent configuration either.
#
# Constraints
#   bash 3.2 (macOS /bin/bash); no python3, jq, Xcode or Homebrew on macOS. On Linux only the Wayland
#   backends need python3. The helpers are embedded and the whole file is parsed before main() runs,
#   so an armed watchdog survives the kit being moved, deleted or unplugged.

RESCUE_FORMAT=1
TAB=$'\t'

EX_OK=0
EX_FAIL=1
EX_USAGE=2
EX_UNSUPPORTED=3
EX_DIFFERS=4
# Internal to layout_diff: the only differences are displays plugged or unplugged since the snapshot.
RC_HOTPLUG=5

usage() {
    cat <<'EOF'
Usage: perdeon-rescue.sh <command> [options]

Commands
  snapshot    record the current native display layout
  restore     put the recorded layout back
  verify      compare the current layout with the snapshot (exit 4 if it differs)
  watch       guard a test run: restore if its process dies or the timeout elapses
  emergency   no snapshot needed: stop a leftover test daemon, make every display visible
  selftest    prove that snapshot and verify work here, without changing anything

Options
  --dir DIR        snapshot directory (default: a new one for snapshot, else the newest)
  --pid PID        watch: process whose death triggers the rescue
  --timeout SECS   watch: act after this many seconds (default 600)
  --force          emergency: skip the snapshot and the "nothing is wrong" check
  --apply          selftest: also re-apply the current layout natively (CI machines)

Exit codes
  0 ok   1 failure   2 usage   3 no native mechanism for this session   4 layout differs
EOF
}

# --------------------------------------------------------------------------------------------------
# Output
# --------------------------------------------------------------------------------------------------

pick_language() {
    case ${PERDEON_RESCUE_LANG:-${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}} in
        tr*) UI_LANG='tr' ;;
        *) UI_LANG='en' ;;
    esac
}

info() { printf '%s\n' "$*"; }
warn() { printf 'perdeon-rescue: %s\n' "$*" >&2; }

# say TURKISH ENGLISH - outcomes a tester reads; diagnostics stay English.
say() {
    if [ "$UI_LANG" = tr ]; then info "$1"; else info "$2"; fi
}

# --------------------------------------------------------------------------------------------------
# Embedded helper: Wayland compositors (python3, standard library only)
# --------------------------------------------------------------------------------------------------

IFS= read -r -d '' WAYLAND_PY <<'PYTHON'
import json
import re
import subprocess
import sys
import time

TRANSFORMS = ["normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"]
KDE_ROTATIONS = {1: 0, 2: 1, 4: 2, 8: 3, 16: 4, 32: 5, 64: 6, 128: 7}
KDE_KEYWORDS = ["normal", "left", "inverted", "right", "flipped", "flipped90", "flipped180", "flipped270"]
MUTTER = "org.gnome.Mutter.DisplayConfig"


class RescueError(Exception):
    pass


def warn(text):
    print("perdeon-rescue: " + text, file=sys.stderr)


def call(*argv):
    try:
        done = subprocess.run(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, timeout=20)
    except (OSError, subprocess.TimeoutExpired) as err:
        raise RescueError("%s: %s" % (argv[0], err))
    out = done.stdout.decode("utf-8", "replace")
    if done.returncode != 0:
        detail = (done.stderr.decode("utf-8", "replace").strip() or out.strip())[:400]
        raise RescueError("%s exited with %d: %s" % (argv[0], done.returncode, detail))
    return out


def num(value):
    return ("%.3f" % float(value)).rstrip("0").rstrip(".")


def logical_size(width, height, scale, transform):
    if transform % 2:
        width, height = height, width
    return int(round(width / scale)), int(round(height / scale))


def is_custom(target):
    """Virtual outputs and hand-made modes are missing from the mode list and need a custom request."""
    return not any((m["width"], m["height"]) == (target["width"], target["height"])
                   and abs(m["refresh"] - target["refresh"]) < 0.02 for m in target["modes"])


def output(name, on, modes, **fields):
    entry = {"name": name, "on": bool(on), "modes": modes, "primary": False, "modeid": "",
             "width": 0, "height": 0, "refresh": 0.0, "x": 0, "y": 0, "w": 0, "h": 0,
             "scale": 1.0, "transform": 0, "mirror": "", "extra": {}}
    entry.update(fields)
    return entry


def mode(mode_id, width, height, refresh, preferred=False, scale=None):
    return {"id": str(mode_id), "width": int(width), "height": int(height),
            "refresh": float(refresh), "preferred": bool(preferred), "scale": scale}


# --- Hyprland -------------------------------------------------------------------------------------

def hyprland_capture():
    return json.loads(call("hyprctl", "-j", "monitors", "all"))


def hyprland_outputs(native):
    names = {str(m["id"]): m["name"] for m in native}
    result = []
    for m in native:
        modes = []
        for text in m.get("availableModes") or []:
            match = re.match(r"(\d+)x(\d+)@([\d.]+)", text)
            if match:
                modes.append(mode(match.group(0), *match.groups()))
        scale = float(m.get("scale") or 1) or 1.0
        transform = int(m.get("transform") or 0)
        w, h = logical_size(m["width"], m["height"], scale, transform)
        mirror = str(m.get("mirrorOf") or "none")
        result.append(output(
            m["name"], not m.get("disabled", False), modes,
            width=m["width"], height=m["height"], refresh=float(m.get("refreshRate") or 0),
            x=m["x"], y=m["y"], w=w, h=h, scale=scale, transform=transform,
            mirror="" if mirror == "none" else names.get(mirror, mirror),
            extra={"ten_bit": "2101010" in str(m.get("currentFormat", ""))}))
    return result


def hyprland_apply(targets, native):
    ordered = sorted(targets, key=lambda t: (not t["on"], bool(t["mirror"])))
    try:
        hyprctl("--batch", " ; ".join("keyword monitor " + hyprland_keyword(t) for t in ordered))
    except RescueError as err:
        # Hyprland dropped "keyword" together with the old configuration language.
        if "unknown request" not in str(err) and "eval" not in str(err):
            raise
        hyprctl("eval", "\n".join("hl.monitor({ %s })" % hyprland_lua(t) for t in ordered))


def hyprctl(*argv):
    # hyprctl exits 0 even when a request is rejected; the reply text is the only verdict.
    reply = [line.strip() for line in call("hyprctl", *argv).split("\n")]
    refused = sorted({line for line in reply if line and line != "ok"})
    if refused:
        raise RescueError("hyprctl: " + "; ".join(refused)[:400])


def hyprland_mode(t):
    return "%dx%d@%s" % (t["width"], t["height"], num(t["refresh"])), "%dx%d" % (t["x"], t["y"])


def hyprland_keyword(t):
    if not t["on"]:
        return t["name"] + ",disable"
    rule = "%s,%s,%s,%s,transform,%d" % ((t["name"],) + hyprland_mode(t) + (num(t["scale"]), t["transform"]))
    if t["extra"]["ten_bit"]:
        rule += ",bitdepth,10"
    return rule + (",mirror," + t["mirror"] if t["mirror"] else "")


def hyprland_lua(t):
    # Lua rules are merged into the previous ones: "disabled" and "mirror" have to be reset explicitly,
    # and everything not named here (color management, bit depth, vrr) keeps the user's setting.
    fields = [("output", t["name"]), ("disabled", not t["on"])]
    if t["on"]:
        fields += zip(("mode", "position"), hyprland_mode(t))
        fields += [("scale", float(num(t["scale"]))), ("transform", t["transform"]), ("mirror", t["mirror"])]
    return ", ".join("%s = %s" % (key, json.dumps(value)) for key, value in fields)


# --- Sway -----------------------------------------------------------------------------------------

def sway_capture():
    return json.loads(call("swaymsg", "-t", "get_outputs", "-r"))


def sway_outputs(native):
    result = []
    for o in native:
        modes = [mode("", m["width"], m["height"], m["refresh"] / 1000.0) for m in o.get("modes") or []]
        current = o.get("current_mode") or {}
        rect = o.get("rect") or {}
        transform = o.get("transform") or "normal"
        result.append(output(
            o["name"], o.get("active", False), modes,
            width=current.get("width", 0), height=current.get("height", 0),
            refresh=current.get("refresh", 0) / 1000.0,
            x=rect.get("x", 0), y=rect.get("y", 0), w=rect.get("width", 0), h=rect.get("height", 0),
            scale=max(float(o.get("scale") or 1), 0.01),
            transform=TRANSFORMS.index(transform) if transform in TRANSFORMS else 0))
    return result


def sway_apply(targets, native):
    commands = []
    for t in sorted(targets, key=lambda t: not t["on"]):
        name = '"%s"' % t["name"]
        if not t["on"]:
            commands.append("output %s disable" % name)
            continue
        commands.append("output %s enable %sposition %d %d transform %s scale %s" % (
            name, sway_mode(t), t["x"], t["y"], TRANSFORMS[t["transform"]], num(t["scale"])))
    call("swaymsg", "--", " ; ".join(commands))


def sway_mode(target):
    if not target["width"]:
        return ""
    return "mode %s%dx%d@%sHz " % ("--custom " if is_custom(target) else "", target["width"],
                                   target["height"], num(target["refresh"]))


# --- Generic wlroots ------------------------------------------------------------------------------

def wlr_capture():
    return json.loads(call("wlr-randr", "--json"))


def wlr_outputs(native):
    result = []
    for o in native:
        modes = [mode("", m["width"], m["height"], m["refresh"], preferred=m.get("preferred"))
                 for m in o.get("modes") or []]
        current = next((m for m in o.get("modes") or [] if m.get("current")), {})
        position = o.get("position") or {}
        scale = float(o.get("scale") or 1) or 1.0
        transform = o.get("transform") or "normal"
        transform = TRANSFORMS.index(transform) if transform in TRANSFORMS else 0
        width, height = current.get("width", 0), current.get("height", 0)
        w, h = logical_size(width, height, scale, transform)
        result.append(output(
            o["name"], o.get("enabled", False), modes, width=width, height=height,
            refresh=float(current.get("refresh", 0)), x=position.get("x", 0), y=position.get("y", 0),
            w=w, h=h, scale=scale, transform=transform))
    return result


def wlr_apply(targets, native):
    argv = ["wlr-randr"]
    for t in sorted(targets, key=lambda t: not t["on"]):
        argv += ["--output", t["name"]]
        if not t["on"]:
            argv.append("--off")
            continue
        argv.append("--on")
        if t["width"]:
            argv += ["--custom-mode" if is_custom(t) else "--mode",
                     "%dx%d@%s" % (t["width"], t["height"], "%.6f" % t["refresh"])]
        argv += ["--pos", "%d,%d" % (t["x"], t["y"]), "--transform", TRANSFORMS[t["transform"]],
                 "--scale", num(t["scale"])]
    call(*argv)


# --- KDE Plasma -----------------------------------------------------------------------------------

def kde_capture():
    # Plasma 5.27's kscreen-doctor can crash on exit while the session is still starting.
    for attempt in range(4):
        try:
            text = call("kscreen-doctor", "-j")
            return json.loads(text[text.index("{"):])
        except (RescueError, ValueError):
            if attempt == 3:
                raise
            time.sleep(0.5)


def kde_outputs(native):
    names = {o["id"]: o["name"] for o in native["outputs"]}
    # Only the order of the priorities means anything; the numbers may start at 0 or have gaps.
    lit = sorted((o for o in native["outputs"] if o.get("enabled")), key=lambda o: int(o.get("priority") or 0))
    ranks = {o["name"]: rank for rank, o in enumerate(lit, 1)}
    result = []
    for o in native["outputs"]:
        if not o.get("connected", True):
            continue
        preferred = [str(p) for p in o.get("preferredModes") or []]
        modes = [mode(m["id"], m["size"]["width"], m["size"]["height"], m["refreshRate"],
                      preferred=str(m["id"]) in preferred) for m in o.get("modes") or []]
        current = next((m for m in modes if m["id"] == str(o.get("currentModeId", ""))), None)
        scale = float(o.get("scale") or 1) or 1.0
        transform = KDE_ROTATIONS.get(int(o.get("rotation") or 1), 0)
        width = current["width"] if current else 0
        height = current["height"] if current else 0
        w, h = logical_size(width, height, scale, transform)
        position = o.get("pos") or {}
        source = o.get("replicationSource") or 0
        priority = ranks.get(o["name"], 0)
        result.append(output(
            o["name"], o.get("enabled", False), modes, modeid=current["id"] if current else "",
            primary=priority == 1, width=width, height=height,
            refresh=current["refresh"] if current else 0.0,
            x=position.get("x", 0), y=position.get("y", 0), w=w, h=h, scale=scale,
            transform=transform, mirror=names.get(source, "") if source else "",
            extra={"priority": priority}))
    return result


def kde_apply(targets, native):
    # KWin saves every change by itself, so putting the layout back also puts the saved one back.
    argv = ["kscreen-doctor"]
    mirroring = any(t["mirror"] for t in targets) or any(o["mirror"] for o in kde_outputs(native))
    # Every priority argument shifts the other outputs, so they must be set in ascending order.
    # kscreen-doctor exits 0 even for modes and outputs it does not know; verify is the only verdict.
    for t in sorted(targets, key=lambda t: (not t["on"], t["extra"].get("priority", 0))):
        prefix = "output.%s." % t["name"]
        if not t["on"]:
            argv.append(prefix + "disable")
            continue
        argv.append(prefix + "enable")
        if mirroring:  # Plasma older than 6.2 rejects the whole command line over this keyword
            argv.append(prefix + "mirror." + (t["mirror"] or "none"))
        if t["modeid"]:
            argv.append(prefix + "mode." + t["modeid"])
        argv += [prefix + "rotation." + KDE_KEYWORDS[t["transform"]], prefix + "scale." + num(t["scale"]),
                 prefix + "position.%d,%d" % (t["x"], t["y"])]
        argv.append(prefix + "priority.%d" % t["extra"]["priority"])
    call(*argv)


# --- GNOME / Mutter -------------------------------------------------------------------------------

class GVariant:
    """Reads the text form gdbus prints. Tuples and arrays become lists, variants are unwrapped."""

    SKIP = re.compile(r"\s*(?:@\S+\s+)?(?:(?:boolean|byte|u?int(?:16|32|64)|handle|double|string"
                      r"|objectpath|signature|just)\s+)*")
    NUMBER = re.compile(r"[-+]?(?:0x[0-9a-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?|inf(?:inity)?|nan)")
    STRING = re.compile(r"b?'((?:[^'\\]|\\.)*)'|b?\"((?:[^\"\\]|\\.)*)\"", re.S)
    ESCAPE = re.compile(r"\\(u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|.)", re.S)
    WORDS = {"true": True, "false": False, "nothing": None}

    def __init__(self, text):
        self.text, self.at = text, 0

    @classmethod
    def parse(cls, text):
        reader = cls(text)
        value = reader.value()
        if text[reader.at:].strip():
            raise RescueError("unexpected text after the D-Bus reply")
        return value

    def peek(self):
        self.at = self.SKIP.match(self.text, self.at).end()
        return self.text[self.at:self.at + 1]

    def value(self):
        head = self.peek()
        if head in "([" and head:
            return self.items({"(": ")", "[": "]"}[head])
        if head == "{":
            return self.mapping()
        if head == "<":
            self.at += 1
            inner = self.value()
            self.expect(">")
            return inner
        match = self.STRING.match(self.text, self.at)
        if match:
            self.at = match.end()
            raw = match.group(1) if match.group(1) is not None else match.group(2)
            return self.ESCAPE.sub(self.unescape, raw)
        for word, meaning in self.WORDS.items():
            if self.text.startswith(word, self.at):
                self.at += len(word)
                return meaning
        match = self.NUMBER.match(self.text, self.at)
        if not match:
            raise RescueError("cannot read the D-Bus reply near %r" % self.text[self.at:self.at + 30])
        self.at = match.end()
        text = match.group(0)
        if "0x" in text:
            return int(text, 16)
        return int(text) if re.match(r"[-+]?\d+$", text) else float(text)

    @staticmethod
    def unescape(match):
        code = match.group(1)
        if code[0] in "uU":
            return chr(int(code[1:], 16))
        return {"n": "\n", "t": "\t", "r": "\r", "a": "\a", "b": "\b", "f": "\f", "v": "\v"}.get(code, code)

    def expect(self, token):
        if self.peek() != token:
            raise RescueError("malformed D-Bus reply near %r" % self.text[self.at:self.at + 30])
        self.at += 1

    def items(self, closing):
        self.at += 1
        result = []
        while self.peek() != closing:
            result.append(self.value())
            if self.peek() == ",":
                self.at += 1
        self.at += 1
        return result

    def mapping(self):
        self.at += 1
        result = {}
        while self.peek() != "}":
            key = self.value()
            self.expect(":")
            result[key] = self.value()
            if self.peek() == ",":
                self.at += 1
        self.at += 1
        return result


def mutter_call(method, *arguments):
    return call("gdbus", "call", "--session", "--dest", MUTTER, "--object-path",
                "/org/gnome/Mutter/DisplayConfig", "--method", MUTTER + "." + method, "--", *arguments)


def gnome_capture():
    serial, monitors, logical, properties = GVariant.parse(mutter_call("GetCurrentState"))
    return {"serial": serial, "monitors": monitors, "logical_monitors": logical, "properties": properties}


def gnome_outputs(native):
    placed = {}
    for logical in native["logical_monitors"]:
        for position, spec in enumerate(logical[5]):
            placed[spec[0]] = (logical, logical[5][0][0] if position else "")
    result = []
    for spec, raw_modes, properties in native["monitors"]:
        modes = [mode(m[0], m[1], m[2], m[3], m[6].get("is-preferred"), m[4]) for m in raw_modes]
        current = next((mode(m[0], m[1], m[2], m[3]) for m in raw_modes if m[6].get("is-current")), None)
        logical, mirror = placed.get(spec[0], (None, ""))
        if not logical or not current:
            result.append(output(spec[0], False, modes))
            continue
        x, y, scale, transform, primary = logical[:5]
        size_scale = scale if native["properties"].get("layout-mode", 1) == 1 else 1.0
        w, h = logical_size(current["width"], current["height"], size_scale, transform)
        keep = {key: properties[key] for key in ("is-underscanning", "color-mode", "rgb-range")
                if key in properties}
        result.append(output(
            spec[0], True, modes, modeid=current["id"], primary=primary, width=current["width"],
            height=current["height"], refresh=current["refresh"], x=x, y=y, w=w, h=h, scale=scale,
            transform=transform, mirror=mirror, extra=keep))
    return result


def gnome_apply(targets, native, layout_mode=None):
    def quoted(text):
        return "'%s'" % str(text).replace("\\", "\\\\").replace("'", "\\'")

    def monitor(target):
        extra, properties = target["extra"], []
        if extra.get("is-underscanning"):
            properties.append("'underscanning': <true>")
        for key in ("color-mode", "rgb-range"):
            if extra.get(key):
                properties.append("'%s': <uint32 %d>" % (key, extra[key]))
        return "(%s, %s, {%s})" % (quoted(target["name"]), quoted(target["modeid"]), ", ".join(properties))

    on = [t for t in targets if t["on"]]
    names = {t["name"] for t in on}
    logical = []
    for t in on:
        if t["mirror"] in names:
            continue
        group = [t] + [m for m in on if m["mirror"] == t["name"]]
        logical.append("(%d, %d, %r, uint32 %d, %s, [%s])" % (
            t["x"], t["y"], float(t["scale"]), t["transform"], "true" if t["primary"] else "false",
            ", ".join(monitor(member) for member in group)))
    properties = "{}"
    if layout_mode and native["properties"].get("supports-changing-layout-mode"):
        properties = "{'layout-mode': <uint32 %d>}" % layout_mode
    # Method 1 is "temporary": Mutter applies it without ever writing monitors.xml.
    mutter_call("ApplyMonitorsConfig", str(native["serial"]), "1", "[%s]" % ", ".join(logical), properties)


# --- Shared planning ------------------------------------------------------------------------------

def preferred_mode(modes):
    flagged = [m for m in modes if m["preferred"]]
    return (flagged or modes or [None])[0]


def at_preferred_size(entry):
    best = preferred_mode(entry["modes"])
    return not best or (best["width"], best["height"]) == (entry["width"], entry["height"])


def use_mode(target, chosen):
    target.update(modeid=chosen["id"], width=chosen["width"], height=chosen["height"],
                  refresh=chosen["refresh"])


def plan_restore(wanted, present, custom_modes):
    now = {o["name"]: o for o in present}
    targets, missing = [], []
    for want in wanted:
        live = now.get(want["name"])
        if live is None:
            if want["on"]:
                missing.append(want["name"])
                warn("%s was unplugged since the snapshot, skipping it" % want["name"])
            continue
        if not want["on"] and not live["on"]:
            continue
        target = dict(want, modes=live["modes"])
        same_size = [m for m in live["modes"]
                     if (m["width"], m["height"]) == (want["width"], want["height"])]
        if want["on"] and live["modes"]:
            closest = min(same_size, default=None, key=lambda m: (abs(m["refresh"] - want["refresh"]),
                                                                  m["id"] != want["modeid"]))
            if closest and (abs(closest["refresh"] - want["refresh"]) < 0.02 or not custom_modes):
                use_mode(target, closest)
            elif not custom_modes:
                warn("%s no longer offers %dx%d, using its preferred mode"
                     % (want["name"], want["width"], want["height"]))
                use_mode(target, preferred_mode(live["modes"]))
        targets.append(target)
    lit = [t for t in targets if t["on"]]
    if missing and lit:
        left, top = min(t["x"] for t in lit), min(t["y"] for t in lit)
        for t in lit:
            t.update(x=t["x"] - left, y=t["y"] - top)
            if t["mirror"] in missing:
                t["mirror"] = ""
        if any(o["primary"] for o in wanted) and not any(t["primary"] for t in lit):
            lit[0]["primary"] = True
            lit[0]["extra"] = dict(lit[0]["extra"], priority=1)
    return targets


def keep_new_displays(targets, wanted, present):
    """Mutter turns off every monitor a layout does not mention, so newly plugged ones are appended."""
    known = {o["name"] for o in wanted}
    edge = max(t["x"] + t["w"] for t in targets if t["on"])
    for live in present:
        if live["on"] and live["name"] not in known:
            targets.append(dict(live, x=edge, y=0, mirror="", primary=False))
            edge += live["w"]


def pack_left_to_right(targets):
    x = 0
    for t in targets:
        t.update(x=x, y=0)
        x += t["w"]
    return targets


def plan_extend(present):
    internal = re.compile(r"^(eDP|LVDS|DSI)", re.I)
    ordered = sorted(present, key=lambda o: (not (o["primary"] and o["on"]), not internal.match(o["name"])))
    targets = []
    for index, live in enumerate(ordered):
        target = dict(live, on=True, mirror="", transform=0, primary=index == 0,
                      extra=dict(live["extra"], priority=index + 1))
        chosen = preferred_mode(live["modes"])
        if live["on"] and at_preferred_size(live):
            pass  # keep a faster refresh rate and the user's scale
        elif chosen:
            use_mode(target, chosen)
            target["scale"] = chosen["scale"] or live["scale"]
        else:
            use_mode(target, mode("", 1920, 1080, 60))
        target["w"], target["h"] = logical_size(target["width"], target["height"], target["scale"], 0)
        targets.append(target)
    return pack_left_to_right(targets)


def state_lines(outputs):
    for o in sorted(outputs, key=lambda o: o["name"]):
        fields = [("conn", 1), ("on", int(o["on"])), ("primary", int(o["primary"])),
                  ("mode", "%dx%d" % (o["width"], o["height"])), ("refresh", num(o["refresh"])),
                  ("x", o["x"]), ("y", o["y"]), ("w", o["w"]), ("h", o["h"]),
                  ("rotation", TRANSFORMS[o["transform"]]), ("scale", num(o["scale"])),
                  ("mirror", o["mirror"] or "-"), ("_modeid", o["modeid"]), ("_pref", int(at_preferred_size(o)))]
        if "priority" in o["extra"]:
            fields.append(("priority", o["extra"]["priority"]))
        yield "\t".join([o["name"]] + ["%s=%s" % f for f in fields])


BACKENDS = {
    "hyprland": (hyprland_capture, hyprland_outputs, hyprland_apply),
    "sway": (sway_capture, sway_outputs, sway_apply),
    "wlr-randr": (wlr_capture, wlr_outputs, wlr_apply),
    "kde-kscreen": (kde_capture, kde_outputs, kde_apply),
    "gnome-mutter": (gnome_capture, gnome_outputs, gnome_apply),
}


def main(backend, action, path=None):
    capture, outputs, apply = BACKENDS[backend]
    gnome = backend == "gnome-mutter"
    if action == "capture":
        native = capture()
        outputs(native)  # refuse to save something that could not be read back
        json.dump(native, sys.stdout)
        return
    if action == "state":
        with open(path, encoding="utf-8") as handle:
            print("\n".join(state_lines(outputs(json.load(handle)))))
        return
    native = capture()
    present = outputs(native)
    if action == "extend":
        apply(plan_extend(present), native)
        return
    with open(path, encoding="utf-8") as handle:
        recorded = json.load(handle)
    wanted = outputs(recorded)
    options = {"layout_mode": recorded["properties"].get("layout-mode")} if gnome else {}
    targets = plan_restore(wanted, present, custom_modes=not gnome and backend != "kde-kscreen")
    if not any(t["on"] for t in targets):
        raise RescueError("none of the displays in the snapshot is connected any more")
    if gnome:
        keep_new_displays(targets, wanted, present)
    try:
        apply(targets, native, **options)
    except RescueError as err:
        warn("%s; retrying with a simpler layout" % err)
        targets = plan_restore(wanted, present, custom_modes=False)
        if gnome:  # Mutter rejects layouts with gaps, which an unplugged middle display leaves behind
            keep_new_displays(targets, wanted, present)
            lit = [t for t in targets if t["on"] and not t["mirror"]]
            pack_left_to_right(sorted(lit, key=lambda t: (t["x"], t["y"])))
        apply(targets, capture(), **options)


try:
    main(*sys.argv[1:])
except RescueError as err:
    warn(str(err))
    sys.exit(1)
except (KeyError, IndexError, TypeError, ValueError) as err:
    warn("unexpected data from the compositor (%s: %s)" % (type(err).__name__, err))
    sys.exit(1)
PYTHON

# --------------------------------------------------------------------------------------------------
# Embedded helper: macOS CoreGraphics through the JXA Objective-C bridge
# --------------------------------------------------------------------------------------------------

IFS= read -r -d '' MACOS_JXA <<'JAVASCRIPT'
ObjC.import('AppKit');
ObjC.import('CoreGraphics');

// bindFunction() only documents scalar types, 'void *' for buffers and struct names. CoreFoundation
// references therefore travel as 'unsigned long': same register, same width on arm64 and x86_64.
const SIGNATURES = {
    CGGetOnlineDisplayList: ['int', ['unsigned int', 'void *', 'void *']],
    CGBeginDisplayConfiguration: ['int', ['void *']],
    CGCancelDisplayConfiguration: ['int', ['unsigned long']],
    CGCompleteDisplayConfiguration: ['int', ['unsigned long', 'unsigned int']],
    CGConfigureDisplayOrigin: ['int', ['unsigned long', 'unsigned int', 'int', 'int']],
    CGConfigureDisplayMirrorOfDisplay: ['int', ['unsigned long', 'unsigned int', 'unsigned int']],
    CGConfigureDisplayWithDisplayMode: ['int', ['unsigned long', 'unsigned int', 'unsigned long', 'unsigned long']],
    CGDisplayCopyDisplayMode: ['unsigned long', ['unsigned int']],
    CGDisplayCopyAllDisplayModes: ['unsigned long', ['unsigned int', 'id']],
    CGDisplayModeGetWidth: ['unsigned long', ['unsigned long']],
    CGDisplayModeGetHeight: ['unsigned long', ['unsigned long']],
    CGDisplayModeGetPixelWidth: ['unsigned long', ['unsigned long']],
    CGDisplayModeGetPixelHeight: ['unsigned long', ['unsigned long']],
    CGDisplayModeGetRefreshRate: ['double', ['unsigned long']],
    CGDisplayModeGetIODisplayModeID: ['int', ['unsigned long']],
    CFArrayGetCount: ['long', ['unsigned long']],
    CFArrayGetValueAtIndex: ['unsigned long', ['unsigned long', 'long']]
};
// Scalar functions the bridge normally provides by itself; bound only when it does not.
const SCALARS = {
    CGDisplayBounds: ['NSRect', ['unsigned int']],
    CGDisplayIsMain: ['unsigned int', ['unsigned int']],
    CGDisplayIsOnline: ['unsigned int', ['unsigned int']],
    CGDisplayIsBuiltin: ['unsigned int', ['unsigned int']],
    CGDisplayMirrorsDisplay: ['unsigned int', ['unsigned int']],
    CGDisplayRotation: ['double', ['unsigned int']],
    CGDisplayVendorNumber: ['unsigned int', ['unsigned int']],
    CGDisplayModelNumber: ['unsigned int', ['unsigned int']],
    CGRestorePermanentDisplayConfiguration: ['void', []]
};
const FOR_SESSION = 1; // kCGConfigureForSession; kCGConfigurePermanently (2) must never appear here
const MAX_DISPLAYS = 32;

function bindAll() {
    Object.keys(SIGNATURES).forEach(name => ObjC.bindFunction(name, SIGNATURES[name]));
    Object.keys(SCALARS).forEach(name => {
        if (typeof $[name] !== 'function') ObjC.bindFunction(name, SCALARS[name]);
    });
}

function buffer(length) {
    return $.NSMutableData.dataWithLength(length);
}

// Reads little-endian unsigned integers of `width` bytes out of an NSData.
function readIntegers(data, width) {
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
    const text = String(ObjC.unwrap(data.base64EncodedStringWithOptions(0))).replace(/[^A-Za-z0-9+\/]/g, '');
    const bytes = [];
    let bits = 0, held = 0;
    for (const letter of text) {
        held = (held << 6 | alphabet.indexOf(letter)) & 0xffffff;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            bytes.push(held >> bits & 0xff);
        }
    }
    const values = [];
    for (let at = 0; at + width <= bytes.length; at += width) {
        let value = 0;
        for (let i = width - 1; i >= 0; i--) value = value * 256 + bytes[at + i];
        values.push(value);
    }
    return values;
}

function check(error, what) {
    if (Number(error) !== 0) throw new Error(what + ' failed: CGError ' + error);
}

function coreGraphicsIds() {
    const list = buffer(4 * MAX_DISPLAYS), count = buffer(4);
    check($.CGGetOnlineDisplayList(MAX_DISPLAYS, list.mutableBytes, count.mutableBytes), 'CGGetOnlineDisplayList');
    return readIntegers(list, 4).slice(0, readIntegers(count, 4)[0]);
}

// `fallback` holds the hexadecimal display ids system_profiler reports, in case the list call fails.
function onlineIds(fallback) {
    let ids = [];
    try {
        ids = coreGraphicsIds();
    } catch (error) {
        ids = fallback.map(text => parseInt(text, 16));
    }
    ids = ids.filter(id => id > 0 && Number($.CGDisplayIsOnline(id)) !== 0);
    if (!ids.length) throw new Error('no online display: this needs a logged-in graphical session');
    return ids.sort((a, b) => a - b);
}

function readDisplay(id) {
    const bounds = $.CGDisplayBounds(id);
    const mode = $.CGDisplayCopyDisplayMode(id);
    const master = Number($.CGDisplayMirrorsDisplay(id));
    const size = mode ? [$.CGDisplayModeGetWidth(mode), $.CGDisplayModeGetHeight(mode)].map(Number) : [0, 0];
    const pixels = mode ? [$.CGDisplayModeGetPixelWidth(mode), $.CGDisplayModeGetPixelHeight(mode)].map(Number) : [0, 0];
    return {
        id: id,
        conn: 1,
        on: 1,
        primary: Number($.CGDisplayIsMain(id)) ? 1 : 0,
        mode: size.join('x'),
        pixels: pixels.join('x'),
        refresh: mode ? Number($.CGDisplayModeGetRefreshRate(mode)).toFixed(2) : '0.00',
        x: Math.round(bounds.origin.x),
        y: Math.round(bounds.origin.y),
        w: Math.round(bounds.size.width),
        h: Math.round(bounds.size.height),
        rotation: Math.round(Number($.CGDisplayRotation(id))),
        mirror: master ? 'cg:' + master : '-',
        _modeid: mode ? Number($.CGDisplayModeGetIODisplayModeID(mode)) : 0,
        _pref: 1,
        _builtin: Number($.CGDisplayIsBuiltin(id)) ? 1 : 0,
        _ident: Number($.CGDisplayVendorNumber(id)) + '-' + Number($.CGDisplayModelNumber(id))
    };
}

function formatDisplay(display) {
    const fields = Object.keys(display).filter(key => key !== 'id').map(key => key + '=' + display[key]);
    return ['cg:' + display.id].concat(fields).join('\t');
}

function parseState(text) {
    return text.split('\n').filter(line => line.startsWith('cg:')).map(line => {
        const fields = line.split('\t');
        const display = { id: Number(fields[0].slice(3)) };
        fields.slice(1).forEach(field => {
            const at = field.indexOf('=');
            display[field.slice(0, at)] = field.slice(at + 1);
        });
        return display;
    });
}

function beginConfiguration() {
    const slot = buffer(8);
    check($.CGBeginDisplayConfiguration(slot.mutableBytes), 'CGBeginDisplayConfiguration');
    const config = readIntegers(slot, 8)[0];
    if (!config) throw new Error('CGBeginDisplayConfiguration returned no transaction');
    return config;
}

function transaction(change) {
    const config = beginConfiguration();
    try {
        change(config);
    } catch (error) {
        $.CGCancelDisplayConfiguration(config);
        throw error;
    }
    check($.CGCompleteDisplayConfiguration(config, FOR_SESSION), 'CGCompleteDisplayConfiguration');
}

// Returns 0 when the mode is gone or cannot be looked up: position and mirroring matter more.
function findMode(id, wantedId) {
    const list = $.CGDisplayCopyAllDisplayModes(id, $({ kCGDisplayResolution: 1 }));
    const count = list ? Number($.CFArrayGetCount(list)) : 0;
    for (let i = 0; i < count; i++) {
        const mode = $.CFArrayGetValueAtIndex(list, i);
        if (Number($.CGDisplayModeGetIODisplayModeID(mode)) === wantedId) return mode;
    }
    return 0;
}

function applySnapshot(text, fallback) {
    const online = onlineIds(fallback);
    const wanted = parseState(text).filter(display => online.indexOf(display.id) >= 0);
    if (!wanted.length) throw new Error('none of the displays in the snapshot is connected any more');
    transaction(config => wanted.forEach(display => {
        const master = display.mirror === '-' ? 0 : Number(display.mirror.slice(3));
        const follows = master && online.indexOf(master) >= 0 ? master : 0;
        check($.CGConfigureDisplayMirrorOfDisplay(config, display.id, follows), 'CGConfigureDisplayMirrorOfDisplay');
        if (follows) return;
        const now = readDisplay(display.id);
        if (now._modeid !== Number(display._modeid) && now.mirror === '-') {
            let mode = 0;
            try { mode = findMode(display.id, Number(display._modeid)); } catch (error) { mode = 0; }
            if (mode) check($.CGConfigureDisplayWithDisplayMode(config, display.id, mode, 0), 'CGConfigureDisplayWithDisplayMode');
        }
        check($.CGConfigureDisplayOrigin(config, display.id, Number(display.x), Number(display.y)), 'CGConfigureDisplayOrigin');
    }));
}

function unmirrorAll(fallback) {
    const mirrored = onlineIds(fallback).filter(id => Number($.CGDisplayMirrorsDisplay(id)) !== 0);
    if (!mirrored.length) return;
    transaction(config => mirrored.forEach(id =>
        check($.CGConfigureDisplayMirrorOfDisplay(config, id, 0), 'CGConfigureDisplayMirrorOfDisplay')));
}

function arrangeSideBySide(fallback) {
    const displays = onlineIds(fallback).map(readDisplay).sort((a, b) => b.primary - a.primary || a.id - b.id);
    let x = 0;
    transaction(config => displays.forEach(display => {
        check($.CGConfigureDisplayOrigin(config, display.id, x, 0), 'CGConfigureDisplayOrigin');
        x += display.w;
    }));
}

// Opens and cancels a transaction: proves the pointer plumbing works here without changing anything.
function probe() {
    const listed = coreGraphicsIds().length;
    check($.CGCancelDisplayConfiguration(beginConfiguration()), 'CGCancelDisplayConfiguration');
    if (typeof $.CGRestorePermanentDisplayConfiguration !== 'function') {
        throw new Error('CGRestorePermanentDisplayConfiguration is not available');
    }
    return 'displays=' + listed;
}

function run(argv) {
    bindAll();
    const action = argv[0], rest = argv.slice(1);
    switch (action) {
    case 'state': return onlineIds(rest).map(id => formatDisplay(readDisplay(id))).join('\n');
    case 'restore-permanent': $.CGRestorePermanentDisplayConfiguration(); return 'ok';
    case 'apply': applySnapshot(rest[0], rest.slice(1)); return 'ok';
    case 'unmirror': unmirrorAll(rest); return 'ok';
    case 'arrange': arrangeSideBySide(rest); return 'ok';
    case 'probe': return probe();
    default: throw new Error('unknown action ' + action);
    }
}
JAVASCRIPT

# --------------------------------------------------------------------------------------------------
# Layout state: one line per display, NAME<TAB>key=value<TAB>..., the same shape on every backend.
# Keys starting with "_" are informative and never compared.
# --------------------------------------------------------------------------------------------------

# layout_diff SNAPSHOT CURRENT - prints one line per difference. 0 equal, 4 differs, 5 only hotplug.
layout_diff() {
    awk '
        function read(side,   parts, n, i, at, key) {
            n = split($0, parts, "\t")
            known[side, parts[1]] = 1
            if (!(parts[1] in listed)) { listed[parts[1]] = 1; names[++total] = parts[1] }
            for (i = 2; i <= n; i++) {
                at = index(parts[i], "=")
                key = substr(parts[i], 1, at - 1)
                value[side, parts[1], key] = substr(parts[i], at + 1)
                if (!(key in ranked)) { ranked[key] = 1; keys[++width] = key }
            }
        }
        function differs(key, a, b) {
            if (a == b) return 0
            if (key != "refresh" && key != "scale") return 1
            return (a - b > 0.011 || b - a > 0.011)
        }
        # Unplugging a display legitimately moves these on the ones that stay.
        function follows_hotplug(key) {
            return key ~ /^(fb|x|y|primary|priority|mirror)$/
        }
        $0 == "" { next }
        FILENAME == ARGV[1] { read(1); next }
        { read(2) }
        END {
            for (i = 1; i <= total; i++) {
                name = names[i]
                was = value[1, name, "on"]; now = value[2, name, "on"]
                if (name == "@screen") { was = 1; now = 1 }
                if (was == 1 && (!((2, name) in known) || (now != 1 && value[2, name, "conn"] == 0))) {
                    if (name != "@screen") { print name ": unplugged since the snapshot"; hotplug++ }
                } else if (!((1, name) in known)) {
                    if (now == 1) { print name ": on now, not present in the snapshot"; hotplug++ }
                } else if (was != now) {
                    if ((2, name) in known) { print name ": " (was == 1 ? "on -> off" : "off -> on"); hard++ }
                } else if (was == 1) {
                    for (k = 1; k <= width; k++) {
                        key = keys[k]
                        if (key ~ /^(_.*|on|conn)$/) continue
                        a = value[1, name, key]; b = value[2, name, key]
                        if (!differs(key, a, b)) continue
                        print name ": " key " " a " -> " b
                        if (follows_hotplug(key)) soft++; else hard++
                    }
                }
            }
            if (hard || (soft && !hotplug)) exit 4
            if (hotplug) exit 5
        }' "$1" "$2"
}

# layout_is_safe STATE - succeeds when every connected display is on, usable and shows its own area.
layout_is_safe() {
    awk '
        function get(key,   i) {
            for (i = 2; i <= NF; i++) if (index($i, key "=") == 1) return substr($i, length(key) + 2)
            return ""
        }
        BEGIN { FS = "\t" }
        $0 == "" || $1 == "@screen" { next }
        get("on") != 1 { if (get("conn") != 0) bad = 1; next }
        {
            if (get("_pref") == 0 || (get("mirror") != "" && get("mirror") != "-")) bad = 1
            x = get("x") + 0; y = get("y") + 0; w = get("w") + 0; h = get("h") + 0
            for (i = 1; i <= lit; i++)
                if (x < X[i] + W[i] && X[i] < x + w && y < Y[i] + H[i] && Y[i] < y + h) bad = 1
            lit++
            X[lit] = x; Y[lit] = y; W[lit] = w; H[lit] = h
        }
        END { exit (bad || !lit) ? 1 : 0 }' "$1"
}

count_lit() {
    grep -c "${TAB}on=1${TAB}" "$1"
}

# --------------------------------------------------------------------------------------------------
# Backend: X11 through xrandr
# --------------------------------------------------------------------------------------------------

# Turns `xrandr --query --verbose` into "S" (state) and "M" (NAME ID MODENAME W H RATE PREFERRED) lines.
x11_parse() {
    awk '
        function flush_mode() {
            if (mode_id == "") return
            modes[++mode_count] = "M\t" name "\t" mode_id "\t" mode_name "\t" mode_w "\t" mode_h "\t" mode_rate "\t" mode_pref
            if (mode_current) { refresh = mode_rate; current_size = mode_w "x" mode_h }
            if (mode_pref) preferred_size = mode_w "x" mode_h
            mode_id = ""
        }
        function flush_output(   i) {
            flush_mode()
            if (name == "") return
            if (connected || on) {
                line = "S\t" name "\tconn=" connected "\ton=" on "\tprimary=" primary
                if (on) {
                    line = line "\tmode=" current_name "\trefresh=" refresh "\tx=" x "\ty=" y "\tw=" w "\th=" h
                    line = line "\trotation=" rotation "\treflect=" reflect "\ttransform=" transform
                    line = line "\tfilter=" filter "\tpanning=" panning "\t_modeid=" current_id
                    line = line "\t_pref=" ((preferred_size == "" || preferred_size == current_size) ? 1 : 0)
                }
                print line
                for (i = 1; i <= mode_count; i++) print modes[i]
            }
            name = ""
        }
        function start_output(   i, rest, geometry) {
            name = $1; connected = ($2 == "connected") ? 1 : 0
            on = primary = x = y = w = h = refresh = mode_count = 0
            current_size = preferred_size = ""
            rotation = "normal"; reflect = "normal"; panning = "-"; filter = "-"
            transform = ""; current_id = ""; current_name = ""
            for (i = 3; i <= NF; i++) {
                if ($i == "primary") primary = 1
                else if ($i ~ /^\(/ && $i !~ /^\(0x/) break
                else if ($i ~ /^[0-9]+x[0-9]+\+/) {
                    on = 1
                    split($i, geometry, /[x+]/)
                    w = geometry[1]; h = geometry[2]; x = geometry[3]; y = geometry[4]
                }
                else if ($i ~ /^\(0x[0-9a-f]+\)$/) current_id = substr($i, 2, length($i) - 2)
                else if ($i ~ /^(normal|left|inverted|right)$/) rotation = $i
                else if ($i == "X" && $(i + 1) == "axis") reflect = "x"
                else if ($i == "Y" && $(i + 1) == "axis") reflect = (reflect == "x" || $(i - 1) == "and") ? "xy" : "y"
            }
            if ($0 ~ / X and Y axis /) reflect = "xy"
            # panning WxH+X+Y [tracking WxH+X+Y] [border L/T/R/B], in the order --panning expects
            for (; i <= NF; i++) {
                if ($i == "panning") panning = $(i + 1)
                if ($i == "tracking") panning = panning "/" $(i + 1)
                if ($i == "border") panning = panning (panning ~ /\// ? "/" : "/0x0+0+0/") $(i + 1)
            }
        }
        /^Screen / {
            for (i = 1; i <= NF; i++) if ($i == "current") { fb_h = $(i + 3); sub(/,/, "", fb_h); fb = $(i + 1) "x" fb_h }
            print "S\t@screen\tfb=" fb
            next
        }
        /^[^ \t]/ { flush_output(); if ($2 == "connected" || $2 == "disconnected" || $2 == "unknown") start_output(); next }
        name == "" { next }
        /^\tTransform:/ { transform = $2 "," $3 "," $4; rows = 1; next }
        rows == 1 || rows == 2 { transform = transform "," $1 "," $2 "," $3; rows++; next }
        rows == 3 { rows = 0; if ($1 == "filter:") { filter = ($2 == "") ? "-" : $2; next } }
        /^  [^ ].* \(0x[0-9a-f]+\)/ {
            flush_mode()
            mode_name = $1; mode_id = $2; gsub(/[()]/, "", mode_id)
            mode_current = ($0 ~ /\*current/) ? 1 : 0; mode_pref = ($0 ~ /\+preferred/) ? 1 : 0
            if (mode_current) current_name = mode_name
            next
        }
        /^ +h: +width/ { mode_w = $3; next }
        /^ +v: +height/ { mode_h = $3; mode_rate = $NF; sub(/Hz$/, "", mode_rate); next }
        END { flush_output() }'
}

x11_capture() {
    xrandr --query --verbose
}

x11_state() {
    x11_parse <"$1" | sed -n "s/^S${TAB}//p"
}

# Prints the xrandr arguments that turn the current setup (parsed, $2) into the snapshot state ($1).
x11_plan_restore() {
    awk -F '\t' '
        function get(key,   i) {
            for (i = 2; i <= NF; i++) if (index($i, key "=") == 1) return substr($i, length(key) + 2)
            return ""
        }
        function note(text) { print "perdeon-rescue: " text > "/dev/stderr" }
        function distance(a, b) { a -= b; return a < 0 ? -a : a } # numeric even when both are text
        # The recorded mode id if the server still knows it, else the same name at the closest rate.
        function find_mode(name,   i, best, gap) {
            for (i = 1; i <= modes[name]; i++)
                if (mode_id[name, i] == want[name, "_modeid"] && mode_name[name, i] == want[name, "mode"] \
                    && distance(mode_rate[name, i], want[name, "refresh"]) < 0.02) return i
            for (i = 1; i <= modes[name]; i++) {
                if (mode_name[name, i] != want[name, "mode"]) continue
                gap = distance(mode_rate[name, i], want[name, "refresh"])
                if (!best || gap < closest) { best = i; closest = gap }
            }
            if (best && closest < 0.02) return best
            exact = 0
            if (best) { note(name ": using " want[name, "mode"] " at " mode_rate[name, best] " Hz"); return best }
            note(name ": mode " want[name, "mode"] " is gone, using the preferred one")
            for (i = 1; i <= modes[name]; i++) if (mode_pref[name, i]) return i
            return 1
        }
        # xrandr prints 16.16 fixed point with six decimals but truncates on input: nudge half a step.
        function exact_transform(text,   part, i, out) {
            split(text, part, ",")
            for (i = 1; i <= 9; i++) {
                if (part[i] != int(part[i])) part[i] = sprintf("%.7f", part[i] + (part[i] > 0 ? 0.0000076 : -0.0000076))
                out = out (i > 1 ? "," : "") part[i]
            }
            return out
        }
        FILENAME == ARGV[1] {
            if ($1 == "@screen") { fb = get("fb"); next }
            order[++count] = $1
            split("on primary mode refresh x y rotation reflect transform filter panning _modeid", fields, " ")
            for (f in fields) want[$1, fields[f]] = get(fields[f])
            next
        }
        $1 == "S" {
            if ($2 == "@screen") next
            present[$2] = 1; live_on[$2] = get("on") + 0; live_conn[$2] = get("conn") + 0; live_pan[$2] = get("panning")
            if (get("primary") == 1) had_primary = 1
        }
        $1 == "M" {
            i = ++modes[$2]
            mode_id[$2, i] = $3; mode_name[$2, i] = $4; mode_rate[$2, i] = $7; mode_pref[$2, i] = $8
        }
        END {
            exact = 1
            for (n = 1; n <= count; n++) {
                name = order[n]
                if (want[name, "on"] != 1) continue
                if (!live_conn[name] || !modes[name]) {
                    note(name " was unplugged since the snapshot, skipping it"); exact = 0; gone++
                    if (want[name, "primary"] == 1) orphaned = 1
                    continue
                }
                lit[++kept] = name
                if (kept == 1 || want[name, "x"] + 0 < left) left = want[name, "x"] + 0
                if (kept == 1 || want[name, "y"] + 0 < top) top = want[name, "y"] + 0
                if (want[name, "primary"] == 1) has_primary = 1
            }
            if (!kept) { note("none of the displays in the snapshot is connected any more"); exit 1 }
            if (!gone) left = top = 0
            for (n = 1; n <= kept; n++) {
                name = lit[n]
                print "--output"; print name
                print "--mode"; print mode_id[name, find_mode(name)]
                print "--pos"; print (want[name, "x"] - left) "x" (want[name, "y"] - top)
                print "--rotate"; print want[name, "rotation"]
                print "--reflect"; print want[name, "reflect"]
                transform = want[name, "transform"]
                plain = (transform == "" || transform == "1.000000,0.000000,0.000000,0.000000,1.000000,0.000000,0.000000,0.000000,1.000000")
                print "--transform"; print plain ? "none" : exact_transform(transform)
                if (!plain && want[name, "filter"] == "nearest") { print "--filter"; print "nearest" }
                if (want[name, "panning"] != "-" && want[name, "panning"] != "") { print "--panning"; print want[name, "panning"] }
                else if (live_pan[name] != "-" && live_pan[name] != "") { print "--panning"; print "0x0" }
                if (want[name, "primary"] == 1 || (orphaned && n == 1)) print "--primary"
            }
            for (n = 1; n <= count; n++) {
                name = order[n]
                if (live_on[name] != 1) continue
                if (want[name, "on"] != 1 || !live_conn[name]) {
                    print "--output"; print name; print "--off"
                    if (want[name, "primary"] == 1) { print "--primary"; has_primary = 1 }
                }
            }
            if (!has_primary && !orphaned && had_primary) print "--noprimary"
            if (exact && fb != "") { print "--fb"; print fb }
        }' "$1" "$2"
}

# Prints the xrandr arguments for every connected display side by side at its preferred resolution.
# A mode in use at that resolution stays: the preferred one is often the slowest of its size.
x11_plan_extend() {
    awk -F '\t' '
        function get(key,   i) {
            for (i = 3; i <= NF; i++) if (index($i, key "=") == 1) return substr($i, length(key) + 2)
            return ""
        }
        function place(name) {
            if (placed[name]++) return
            print "--output"; print name; print "--mode"; print id[name]; print "--pos"; print (x + 0) "x0"
            print "--rotate"; print "normal"; print "--reflect"; print "normal"; print "--transform"; print "none"
            if (panned[name]) { print "--panning"; print "0x0" }
            if (!x) print "--primary"
            x += width[name]
        }
        $1 == "S" && $2 != "@screen" {
            if (get("conn") == 0) { if (get("on") == 1) dark[++darks] = $2; next }
            if (get("primary") == 1) primary = $2
            else if (!internal && $2 ~ /^(eDP|LVDS|DSI)/) internal = $2
            panned[$2] = (get("panning") != "" && get("panning") != "-")
            if (get("on") == 1 && get("_pref") == 1) keep[$2] = get("_modeid")
            names[++count] = $2
        }
        $1 == "M" && $2 in keep { if ($3 == keep[$2]) { id[$2] = $3; width[$2] = $5 }; next }
        $1 == "M" && (!($2 in id) || ($8 == 1 && !preferred[$2])) { id[$2] = $3; width[$2] = $5; preferred[$2] = $8 }
        END {
            if (primary in id) place(primary)
            if (internal in id) place(internal)
            for (i = 1; i <= count; i++) if (names[i] in id) place(names[i])
            for (i = 1; i <= darks; i++) { print "--output"; print dark[i]; print "--off" }
            exit x ? 0 : 1
        }' "$1"
}

# x11_apply PLAN - one xrandr transaction; if the driver refuses it, one display at a time.
x11_apply() {
    local arg plan group failed
    plan=()
    while IFS= read -r arg; do plan[${#plan[@]}]=$arg; done <"$1"
    [ ${#plan[@]} -gt 0 ] || return 0
    xrandr "${plan[@]}" && return 0
    warn "xrandr refused the combined change, applying it one display at a time"
    group=()
    failed=0
    for arg in "${plan[@]}" --output; do
        case $arg in
            --output | --fb | --noprimary)
                if [ ${#group[@]} -gt 1 ]; then xrandr "${group[@]}" || failed=1; fi
                group=()
                ;;
        esac
        group[${#group[@]}]=$arg
    done
    return $failed
}

x11_change() {
    x11_capture >"$WORK/x11.raw" || return 1
    x11_parse <"$WORK/x11.raw" >"$WORK/x11.now"
    if [ "$1" = extend ]; then
        x11_plan_extend "$WORK/x11.now" >"$WORK/x11.plan" || return 1
    else
        x11_plan_restore "$2" "$WORK/x11.now" >"$WORK/x11.plan" || return 1
    fi
    x11_apply "$WORK/x11.plan"
}

# --------------------------------------------------------------------------------------------------
# Backend: macOS
# --------------------------------------------------------------------------------------------------

# Hexadecimal display ids as seen by system_profiler, the second opinion on what is connected.
macos_profiler_ids() {
    system_profiler SPDisplaysDataType -json 2>/dev/null |
        sed -n 's/.*"_spdisplays_displayID"[^"]*"\([0-9A-Fa-f]*\)".*/\1/p'
}

macos_jxa() {
    osascript -l JavaScript -e "$MACOS_JXA" "$@"
}

# Runs a JXA action; system_profiler takes seconds, so it is only asked when the first try failed.
macos_run() {
    macos_jxa "$@" 2>"$WORK/jxa.err" && return 0
    local ids
    ids=$(macos_profiler_ids)
    # shellcheck disable=SC2086 # hexadecimal ids, one word each
    if [ -n "$ids" ] && macos_jxa "$@" $ids 2>"$WORK/jxa.err"; then return 0; fi
    sed 's/^/perdeon-rescue: osascript: /' "$WORK/jxa.err" >&2
    return 1
}

macos_restore() {
    macos_run restore-permanent >/dev/null && wait_for_match "$1" 6 && return 0
    info "The permanent configuration is not the recorded one; re-applying the snapshot for this session."
    macos_run apply "$(cat "$1")" >/dev/null
}

macos_extend() {
    macos_run restore-permanent >/dev/null && wait_until_safe 6 && return 0
    macos_run unmirror >/dev/null && wait_until_safe 6 && return 0
    macos_run arrange >/dev/null
}

# --------------------------------------------------------------------------------------------------
# Backend dispatch
# --------------------------------------------------------------------------------------------------

backend_capture() { # NATIVE_FILE
    case $BACKEND in
        x11-xrandr) x11_capture >"$1" ;;
        macos-coregraphics) macos_run state | tr '\r' '\n' >"$1" && [ -s "$1" ] ;;
        *) python3 -I -c "$WAYLAND_PY" "$BACKEND" capture >"$1" ;;
    esac
}

backend_state() { # NATIVE_FILE
    case $BACKEND in
        x11-xrandr) x11_state "$1" ;;
        macos-coregraphics) cat "$1" ;;
        *) python3 -I -c "$WAYLAND_PY" "$BACKEND" state "$1" ;;
    esac
}

backend_restore() { # NATIVE_FILE STATE_FILE
    case $BACKEND in
        x11-xrandr) x11_change restore "$2" ;;
        macos-coregraphics) macos_restore "$2" ;;
        *) python3 -I -c "$WAYLAND_PY" "$BACKEND" restore "$1" ;;
    esac
}

backend_extend() {
    case $BACKEND in
        x11-xrandr) x11_change extend ;;
        macos-coregraphics) macos_extend ;;
        *) python3 -I -c "$WAYLAND_PY" "$BACKEND" extend ;;
    esac
}

current_state() { # STATE_FILE
    backend_capture "$WORK/current.native" && backend_state "$WORK/current.native" >"$1" && [ -s "$1" ]
}

# wait_for_match STATE_FILE SECONDS - polls until the live layout equals it; leaves the last diff.
wait_for_match() {
    local tries rc
    tries=$(($2 * 2))
    while :; do
        rc=$EX_FAIL
        if current_state "$WORK/current.state"; then
            layout_diff "$1" "$WORK/current.state" >"$WORK/diff"
            rc=$?
        fi
        case $rc in "$EX_OK" | "$RC_HOTPLUG") return $rc ;; esac
        tries=$((tries - 1))
        [ $tries -gt 0 ] || return $rc
        sleep 0.5
    done
}

wait_until_safe() { # SECONDS
    local tries
    tries=$(($1 * 2))
    while :; do
        current_state "$WORK/current.state" && layout_is_safe "$WORK/current.state" && return 0
        tries=$((tries - 1))
        [ $tries -gt 0 ] || return 1
        sleep 0.5
    done
}

# --------------------------------------------------------------------------------------------------
# Session detection
# --------------------------------------------------------------------------------------------------

have() { command -v "$1" >/dev/null 2>&1; }

detect_platform() {
    case $(uname -s) in
        Darwin) PLATFORM=macos ;;
        Linux) PLATFORM=linux ;;
        *) warn "unsupported operating system: $(uname -s)"; return $EX_UNSUPPORTED ;;
    esac
}

mutter_is_running() {
    have gdbus && gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
        --method org.freedesktop.DBus.NameHasOwner org.gnome.Mutter.DisplayConfig 2>/dev/null | grep -q true
}

display_is_xwayland() {
    local number=${DISPLAY#*:}
    xrandr >/dev/null 2>&1 # some compositors only start XWayland for the first client
    pgrep -f "(^|/)Xwayland :${number%%.*}( |\$)" >/dev/null 2>&1
}

detect_wayland_backend() {
    if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ] && have hyprctl; then
        BACKEND=hyprland
    elif [ -n "${SWAYSOCK:-}" ] && have swaymsg; then
        BACKEND=sway
    elif mutter_is_running; then
        BACKEND=gnome-mutter
    else
        case ${XDG_CURRENT_DESKTOP:-} in
            *KDE*)
                have kscreen-doctor || {
                    warn "KDE Plasma session without kscreen-doctor; install the libkscreen tools"
                    return $EX_UNSUPPORTED
                }
                BACKEND=kde-kscreen
                ;;
            *GNOME*)
                warn "GNOME session, but its display service cannot be reached through gdbus"
                return $EX_UNSUPPORTED
                ;;
            *)
                if have wlr-randr; then
                    BACKEND=wlr-randr
                else
                    warn "no native display tool for this Wayland session (${XDG_CURRENT_DESKTOP:-unknown desktop}); wlroots compositors need wlr-randr"
                    return $EX_UNSUPPORTED
                fi
                ;;
        esac
    fi
}

wayland_backend_is_usable() {
    if ! have python3; then
        warn "the $BACKEND backend needs python3 to read the compositor's answers"
        return $EX_UNSUPPORTED
    fi
    if [ "$BACKEND" = wlr-randr ] && wlr-randr --json 2>&1 | grep -q 'unrecognized option'; then
        warn "this wlr-randr is too old (it has no --json option)"
        return $EX_UNSUPPORTED
    fi
}

# Sets BACKEND, or returns 3 with an explanation. Same Wayland/X11 precedence as Perdeon itself.
detect_backend() {
    if [ "$PLATFORM" = macos ]; then
        have osascript || { warn "osascript is missing"; return $EX_UNSUPPORTED; }
        BACKEND=macos-coregraphics
        return 0
    fi
    if [ -n "${WAYLAND_DISPLAY:-}" ] || [ "${XDG_SESSION_TYPE:-}" = wayland ]; then
        detect_wayland_backend && wayland_backend_is_usable
        return
    fi
    if [ -z "${DISPLAY:-}" ]; then
        warn "no graphical session found (DISPLAY and WAYLAND_DISPLAY are both unset)"
        return $EX_UNSUPPORTED
    fi
    have xrandr || { warn "xrandr is missing; install your distribution's xrandr package"; return $EX_UNSUPPORTED; }
    if display_is_xwayland; then
        warn "DISPLAY=$DISPLAY is XWayland; run this from the Wayland session itself"
        return $EX_UNSUPPORTED
    fi
    BACKEND=x11-xrandr
}

# --------------------------------------------------------------------------------------------------
# Snapshot directory
# --------------------------------------------------------------------------------------------------

SESSION_VARIABLES="DISPLAY XAUTHORITY WAYLAND_DISPLAY XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS
XDG_SESSION_TYPE XDG_CURRENT_DESKTOP SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE"

state_root() {
    if [ "$PLATFORM" = macos ]; then
        printf '%s\n' "$HOME/Library/Application Support/PerdeonTest"
    else
        printf '%s\n' "${XDG_STATE_HOME:-$HOME/.local/state}/perdeon-test"
    fi
}

newest_snapshot_dir() {
    local meta best=
    for meta in "$(state_root)"/*/snapshot.meta; do
        [ -f "$meta" ] || continue
        if [ -z "$best" ] || [ "$meta" -nt "$best" ]; then best=$meta; fi
    done
    [ -n "$best" ] && printf '%s\n' "${best%/snapshot.meta}"
}

meta_get() { # DIR KEY
    sed -n "s/^$2=//p" "$1/snapshot.meta" 2>/dev/null | head -n 1
}

snapshot_age_hours() { # DIR
    local taken
    taken=$(file_mtime "$1/snapshot.meta") || return 1
    echo $((($(date +%s) - taken) / 3600))
}

file_mtime() {
    stat -c %Y "$1" 2>/dev/null || stat -f %m "$1" 2>/dev/null
}

# From a text console there is no DISPLAY; the snapshot remembers which session it belongs to.
adopt_recorded_session() { # DIR
    local name value
    [ "$PLATFORM" = linux ] && [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || return 0
    for name in $SESSION_VARIABLES; do
        value=$(meta_get "$1" "env.$name")
        [ -n "$value" ] && export "$name=$value"
    done
}

# require_snapshot - resolves DIR, adopts its session if needed and checks it belongs to this one.
require_snapshot() {
    [ -n "$DIR" ] || DIR=$(newest_snapshot_dir) || {
        warn "no snapshot found under $(state_root)"
        return $EX_FAIL
    }
    [ -f "$DIR/snapshot.meta" ] && [ -s "$DIR/snapshot.native.state" ] || {
        warn "no usable snapshot in $DIR"
        return $EX_FAIL
    }
    [ "$(meta_get "$DIR" format)" = "$RESCUE_FORMAT" ] || {
        warn "the snapshot in $DIR has an unknown format"
        return $EX_FAIL
    }
    adopt_recorded_session "$DIR"
    detect_backend || return
    local recorded
    recorded=$(meta_get "$DIR" backend)
    [ "$recorded" = "$BACKEND" ] || {
        warn "the snapshot was taken with $recorded but this session uses $BACKEND"
        return $EX_UNSUPPORTED
    }
}

prepare_work_dir() {
    [ -n "$WORK" ] && return 0
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/perdeon-rescue.XXXXXX") || {
        warn "cannot create a temporary directory"
        return $EX_FAIL
    }
    trap 'rm -rf "$WORK"' EXIT
}

# --------------------------------------------------------------------------------------------------
# Processes
# --------------------------------------------------------------------------------------------------

# Prints a token that identifies this very process (its start time). Fails when it is gone or a zombie,
# so a recycled PID never looks like the original process.
process_token() {
    local stat
    if [ "$PLATFORM" = linux ]; then
        IFS= read -r -d '' stat 2>/dev/null <"/proc/$1/stat"
        [ -n "$stat" ] || return 1
        # The command name may contain spaces and parentheses; the fields start after the last one.
        # shellcheck disable=SC2086
        set -- ${stat##*) }
        case $1 in Z | X | x) return 1 ;; esac
        printf '%s\n' "${20}"
    else
        stat=$(LC_ALL=C ps -o stat= -o lstart= -p "$1" 2>/dev/null)
        # shellcheck disable=SC2086
        set -- $stat
        case ${1:-Z} in Z*) return 1 ;; esac
        shift
        printf '%s\n' "$*"
    fi
}

process_name() {
    local path
    # macOS prints the full path of the executable for "comm", Linux needs /proc for that.
    path=
    [ "$PLATFORM" = linux ] && path=$(readlink "/proc/$1/exe" 2>/dev/null)
    [ -n "$path" ] || path=$(ps -o comm= -p "$1" 2>/dev/null) || return 1
    path=${path% (deleted)}
    printf '%s\n' "${path##*/}"
}

# Seconds since the process started, from ps etime ([[dd-]hh:]mm:ss), the only form macOS has.
process_age() {
    ps -o etime= -p "$1" 2>/dev/null | awk '
        { n = split($1, part, /[-:]/); if (n < 2) exit 1
          s = part[n] + 60 * part[n - 1]; if (n > 2) s += 3600 * part[n - 2]; if (n > 3) s += 86400 * part[n - 3]
          print s; found = 1 }
        END { exit found ? 0 : 1 }'
}

# stop_test_daemon DIR - stops the daemon the harness recorded and sets DAEMON_RESULT.
stop_test_daemon() {
    local pid name token age written waited
    DAEMON_RESULT=none
    [ -f "$1/daemon.pid" ] || return 0
    pid=$(tr -cd '0-9' <"$1/daemon.pid")
    [ -n "$pid" ] && [ "$pid" -gt 1 ] || return 0
    DAEMON_RESULT=already-gone
    token=$(process_token "$pid") || return 0
    name=$(process_name "$pid")
    if [ "$name" != perdeon ]; then
        DAEMON_RESULT='not-perdeon'
        return 0
    fi
    # Started after the PID was written down: the number was recycled, possibly for the user's own Perdeon.
    if age=$(process_age "$pid") && written=$(file_mtime "$1/daemon.pid") &&
        [ $(($(date +%s) - age)) -gt $((written + 5)) ]; then
        DAEMON_RESULT='pid-recycled'
        return 0
    fi
    kill -TERM "$pid" 2>/dev/null
    waited=0
    while [ "$(process_token "$pid")" = "$token" ]; do
        if [ $waited -eq 6 ]; then
            warn "test daemon $pid ignored TERM for 3 s, killing it"
            kill -KILL "$pid" 2>/dev/null
        elif [ $waited -gt 12 ]; then
            DAEMON_RESULT=still-running
            return 1
        fi
        sleep 0.5
        waited=$((waited + 1))
    done
    DAEMON_RESULT=stopped
}

# --------------------------------------------------------------------------------------------------
# Commands
# --------------------------------------------------------------------------------------------------

take_snapshot() { # DIR
    local name value
    if [ -e "$1/snapshot.meta" ]; then
        warn "$1 already holds a snapshot; refusing to overwrite the original layout"
        return $EX_FAIL
    fi
    if ! backend_capture "$WORK/new.raw" || ! backend_state "$WORK/new.raw" >"$WORK/new.state"; then
        warn "could not read the display layout"
        return $EX_FAIL
    fi
    if [ "$(count_lit "$WORK/new.state")" -eq 0 ]; then
        warn "no display is on; nothing worth recording"
        return $EX_FAIL
    fi
    umask 077
    mkdir -p "$1" && cp "$WORK/new.raw" "$1/snapshot.native.raw" &&
        cp "$WORK/new.state" "$1/snapshot.native.state" || return $EX_FAIL
    {
        echo "format=$RESCUE_FORMAT"
        echo "platform=$PLATFORM"
        echo "backend=$BACKEND"
        echo "created=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
        if [ "$PLATFORM" = linux ]; then
            for name in $SESSION_VARIABLES; do
                eval "value=\${$name:-}"
                if [ -n "$value" ]; then echo "env.$name=$value"; fi
            done
        fi
    } >"$1/snapshot.meta.tmp" && mv -f "$1/snapshot.meta.tmp" "$1/snapshot.meta" || return $EX_FAIL
}

cmd_snapshot() {
    detect_backend && prepare_work_dir || return
    [ -n "$DIR" ] || DIR="$(state_root)/$(date +%Y%m%d-%H%M%S)"
    take_snapshot "$DIR" || return
    say "Ekran düzeni kaydedildi: $DIR" "Display layout recorded: $DIR"
}

# restore_snapshot - brings DIR's layout back; a display unplugged in the meantime is not a failure.
restore_snapshot() {
    local state=$DIR/snapshot.native.state rc
    if current_state "$WORK/current.state" && layout_diff "$state" "$WORK/current.state" >/dev/null; then
        info "The layout already matches the snapshot; nothing to change."
        return 0
    fi
    backend_restore "$DIR/snapshot.native.raw" "$state" || warn "the native tool reported an error"
    wait_for_match "$state" 6
    rc=$?
    case $rc in
        "$EX_OK") return 0 ;;
        "$RC_HOTPLUG")
            cat "$WORK/diff"
            return 0
            ;;
    esac
    warn "the layout still differs from the snapshot:"
    cat "$WORK/diff" >&2
    return $EX_FAIL
}

cmd_restore() {
    prepare_work_dir && require_snapshot || return
    if restore_snapshot; then
        say "Ekran düzeni geri yüklendi." "Display layout restored."
        return 0
    fi
    say "Ekran düzeni tam olarak geri yüklenemedi." "The display layout could not be fully restored."
    logout_hint
    return $EX_FAIL
}

logout_hint() {
    say "Oturumu kapatıp yeniden açmak veya sistemin ekran ayarları da düzeni geri getirir." \
        "Logging out and back in, or the system display settings, will also bring it back."
}

cmd_verify() {
    prepare_work_dir && require_snapshot || return
    current_state "$WORK/current.state" || {
        warn "could not read the display layout"
        return $EX_FAIL
    }
    if layout_diff "$DIR/snapshot.native.state" "$WORK/current.state"; then
        info "Layout matches the snapshot."
        return 0
    fi
    return $EX_DIFFERS
}

is_session_leader() {
    local stat
    IFS= read -r -d '' stat 2>/dev/null <"/proc/$$/stat"
    # shellcheck disable=SC2086
    set -- ${stat##*) }
    [ "${4:-}" = "$$" ]
}

# Moves the watchdog into its own session so that neither the harness, its terminal nor Ctrl+C can
# take it down. Without setsid (macOS) the ignored signals do the job, exactly like nohup.
detach_watch() {
    trap '' HUP INT QUIT TSTP PIPE
    if [ "$PLATFORM" != linux ] || [ -n "${PERDEON_RESCUE_DETACHED:-}" ] || is_session_leader ||
        ! have setsid || [ ! -f "$SELF" ]; then
        return 0
    fi
    export PERDEON_RESCUE_DETACHED=1 PERDEON_RESCUE_PARENT_TOKEN=$PARENT_TOKEN
    # A process-group leader makes setsid fork; --wait keeps this process in the foreground then.
    if setsid --help 2>&1 | grep -q -e --wait; then
        exec setsid --wait "$BASH" "$SELF" watch --dir "$DIR" --pid "$PARENT_PID" --timeout "$TIMEOUT"
    fi
    exec setsid "$BASH" "$SELF" watch --dir "$DIR" --pid "$PARENT_PID" --timeout "$TIMEOUT"
}

log() { printf '%s %s\n' "$(date +%H:%M:%S)" "$*"; }

rescue_after_failure() { # REASON
    local outcome=failed attempt
    trap '' TERM
    log "acting: $1"
    stop_test_daemon "$DIR"
    log "test daemon: $DAEMON_RESULT"
    for attempt in 1 2 3; do
        if restore_snapshot; then
            outcome=restored
            break
        fi
        log "restore attempt $attempt failed"
        sleep 1
    done
    log "outcome: $outcome"
    printf 'reason=%s\noutcome=%s\ndaemon=%s\ntime=%s\n' "$1" "$outcome" "$DAEMON_RESULT" \
        "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"$DIR/rescued.tmp" && mv -f "$DIR/rescued.tmp" "$DIR/rescued"
    [ $outcome = restored ]
}

cmd_watch() {
    [ -n "$DIR" ] && [ -n "$PARENT_PID" ] || {
        warn "watch needs --dir and --pid"
        return $EX_USAGE
    }
    PARENT_TOKEN=${PERDEON_RESCUE_PARENT_TOKEN:-$(process_token "$PARENT_PID")}
    case $DIR in /*) ;; *) DIR=$PWD/$DIR ;; esac
    rm -f "$DIR/watch.ready" "$DIR/rescued"
    detach_watch
    require_snapshot || return
    prepare_work_dir || return
    cd / || return
    exec >>"$DIR/watch.log" 2>&1 </dev/null
    # Being told to stop before the harness is done is one more way for a test to end badly.
    trap 'TERMINATED=1' TERM
    TERMINATED=0
    SECONDS=0
    printf 'pid=%s\nparent=%s\ntimeout=%s\n' "$$" "$PARENT_PID" "$TIMEOUT" >"$DIR/watch.ready.tmp" &&
        mv -f "$DIR/watch.ready.tmp" "$DIR/watch.ready" || return $EX_FAIL
    log "watching process $PARENT_PID for at most $TIMEOUT s, backend $BACKEND"
    while :; do
        [ -e "$DIR/done" ] && break
        if [ $TERMINATED -eq 1 ]; then
            rescue_after_failure terminated
            return
        fi
        if [ -z "$PARENT_TOKEN" ] || [ "$(process_token "$PARENT_PID")" != "$PARENT_TOKEN" ]; then
            [ -e "$DIR/done" ] && break
            rescue_after_failure parent-exited
            return
        fi
        if [ $SECONDS -ge "$TIMEOUT" ]; then
            rescue_after_failure timeout
            return
        fi
        sleep 0.5
    done
    log "finished normally, nothing to do"
}

# A snapshot is worth restoring blindly while its test never finished, or when it is from today.
snapshot_is_relevant() { # DIR
    local age
    [ -e "$1/done" ] || grep -q '^outcome=restored' "$1/rescued" 2>/dev/null || return 0
    age=$(snapshot_age_hours "$1") && [ "$age" -lt 24 ]
}

cmd_emergency() {
    local dir newest
    say "Perdeon ekran kurtarma: ekranlar kontrol ediliyor..." "Perdeon display rescue: checking the displays..."
    prepare_work_dir || return
    newest=${DIR:-$(newest_snapshot_dir)}
    for dir in "$DIR" "$(state_root)"/*; do
        [ -n "$dir" ] && [ -f "$dir/daemon.pid" ] || continue
        stop_test_daemon "$dir"
        if [ "$DAEMON_RESULT" = stopped ]; then
            say "Açık kalmış test Perdeon'u kapatıldı." "A leftover test instance of Perdeon was stopped."
        fi
    done
    [ -n "$newest" ] && adopt_recorded_session "$newest"
    detect_backend || {
        say "Bu oturumda ekranlar otomatik düzeltilemiyor." "The displays cannot be repaired automatically in this session."
        logout_hint
        return $EX_UNSUPPORTED
    }
    if [ $FORCE -eq 0 ]; then
        if [ -n "$newest" ] && snapshot_is_relevant "$newest" && (DIR=$newest && require_snapshot) 2>/dev/null; then
            DIR=$newest
            if restore_snapshot; then
                [ -e "$DIR/done" ] || printf 'reason=emergency\noutcome=restored\n' >"$DIR/rescued"
                say "Tamam: ekranlar test öncesindeki düzende." "Done: the displays are back to their layout from before the test."
                return 0
            fi
        elif wait_until_safe 1; then
            say "Tüm ekranlar açık ve görünür; hiçbir şey değiştirilmedi." "Every display is on and visible; nothing was changed."
            return 0
        fi
    fi
    backend_extend || warn "the native tool reported an error"
    if wait_until_safe 6; then
        say "Tamam: tüm ekranlar açıldı ve yan yana dizildi." "Done: every display is on, side by side."
        say "Çözünürlük, yön ve sıralamayı sistemin ekran ayarlarından değiştirebilirsiniz." \
            "Resolution, orientation and order can be changed in the system display settings."
        return 0
    fi
    if [ -s "$WORK/current.state" ] && [ "$(count_lit "$WORK/current.state")" -gt 0 ]; then
        say "En az bir ekran açık, ancak hepsi yan yana dizilemedi." "At least one display is on, but not all of them could be extended."
    else
        say "Ekranlar otomatik düzeltilemedi." "The displays could not be repaired automatically."
    fi
    logout_hint
    return $EX_FAIL
}

cmd_selftest() {
    local dir
    detect_backend && prepare_work_dir || return
    dir=$WORK/selftest
    info "backend: $BACKEND"
    take_snapshot "$dir" || return
    info "snapshot: ok, $(count_lit "$dir/snapshot.native.state") display(s) on"
    if ! current_state "$WORK/current.state" || ! layout_diff "$dir/snapshot.native.state" "$WORK/current.state"; then
        warn "selftest: an unchanged layout does not verify"
        return $EX_FAIL
    fi
    info "verify: ok"
    awk '{ gsub(/\tx=/, "\tx=1"); print }' "$dir/snapshot.native.state" >"$WORK/moved.state"
    layout_diff "$WORK/moved.state" "$WORK/current.state" >/dev/null
    [ $? -eq $EX_DIFFERS ] || {
        warn "selftest: a moved display was not detected"
        return $EX_FAIL
    }
    info "difference detection: ok"
    if [ "$PLATFORM" = macos ]; then
        macos_jxa probe || {
            warn "selftest: CoreGraphics transactions do not work through osascript"
            return $EX_FAIL
        }
        info "CoreGraphics transaction (opened and cancelled): ok"
        info "system_profiler displays: $(macos_profiler_ids | wc -l | tr -d ' ')"
    fi
    if [ $APPLY -eq 1 ]; then
        backend_restore "$dir/snapshot.native.raw" "$dir/snapshot.native.state" || return $EX_FAIL
        if [ "$PLATFORM" = macos ]; then
            macos_run apply "$(cat "$dir/snapshot.native.state")" >/dev/null || return $EX_FAIL
        fi
        wait_for_match "$dir/snapshot.native.state" 6 || {
            cat "$WORK/diff" >&2
            return $EX_FAIL
        }
        info "re-applying the current layout: ok"
    fi
    info "selftest passed"
}

# --------------------------------------------------------------------------------------------------

is_number() { case $1 in '' | *[!0-9]*) return 1 ;; esac; }

main() {
    local command=${1:-}
    DIR='' PARENT_PID='' TIMEOUT=600 FORCE=0 APPLY=0 WORK='' BACKEND=''
    pick_language
    [ $# -gt 0 ] && shift
    while [ $# -gt 0 ]; do
        case $1 in
            --dir | --pid | --timeout)
                [ -n "${2:-}" ] || { warn "$1 needs a value"; return $EX_USAGE; }
                case $1 in
                    --dir) DIR=${2%/} ;;
                    --pid) PARENT_PID=$2 ;;
                    --timeout) TIMEOUT=$2 ;;
                esac
                shift
                ;;
            --force) FORCE=1 ;;
            --apply) APPLY=1 ;;
            -h | --help) command=help ;;
            *) warn "unknown option: $1"; return $EX_USAGE ;;
        esac
        shift
    done
    is_number "$TIMEOUT" && [ "$TIMEOUT" -gt 0 ] || { warn "--timeout needs a positive number of seconds"; return $EX_USAGE; }
    [ -z "$PARENT_PID" ] || is_number "$PARENT_PID" || { warn "--pid needs a process id"; return $EX_USAGE; }
    case $command in
        snapshot | restore | verify | watch | emergency | selftest) ;;
        help | -h | --help) usage; return ;;
        *) usage >&2; return $EX_USAGE ;;
    esac
    detect_platform || return
    # Native tools localise their output; everything here parses it.
    export LC_ALL=C
    case $command in
        snapshot) cmd_snapshot ;;
        restore) cmd_restore ;;
        verify) cmd_verify ;;
        watch) cmd_watch ;;
        emergency) cmd_emergency ;;
        selftest) cmd_selftest ;;
    esac
}

case $0 in /*) SELF=$0 ;; *) SELF=$PWD/$0 ;; esac
PATH=$PATH:/usr/bin:/bin:/usr/sbin:/sbin
main "$@"
exit $?
