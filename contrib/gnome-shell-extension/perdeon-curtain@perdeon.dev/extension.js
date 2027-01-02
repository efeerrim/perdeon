// SPDX-License-Identifier: GPL-3.0-or-later
// Perdeon Curtain Bridge — Optional GNOME Shell 45+ Extension
//
// Exposes a narrow, user-session-only D-Bus interface (`tr.perdeon.GnomeCurtain`)
// so Perdeon can place non-focusing secondary display poster curtains on GNOME
// Wayland using official GNOME Shell layout APIs (`Main.layoutManager`, `St.Widget`).
//
// Security boundaries:
// - Session D-Bus only (current desktop user).
// - Zero shell execution, zero global pointer warping. Of windows it reads only the monitor and the
//   type, to move them out from behind a strict curtain.
// - Validates hex colors and local file paths before applying CSS styling.

import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';
import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as Config from 'resource:///org/gnome/shell/misc/config.js';

const BUS_NAME = 'tr.perdeon.GnomeCurtain';
const OBJECT_PATH = '/tr/perdeon/GnomeCurtain';
const EXT_VERSION = '1.4';
const SHELL_MAJOR = Number.parseInt(Config.PACKAGE_VERSION);
let InputStream;
const RESCUED_TYPES = [
    Meta.WindowType.NORMAL,
    Meta.WindowType.DIALOG,
    Meta.WindowType.MODAL_DIALOG,
    Meta.WindowType.UTILITY,
];

const DBUS_IFACE_XML = `
<node>
  <interface name="tr.perdeon.GnomeCurtain">
    <method name="Ping">
      <arg type="s" direction="out" name="version"/>
    </method>
    <method name="SetCurtain">
      <arg type="s" direction="in" name="connector"/>
      <arg type="i" direction="in" name="x"/>
      <arg type="i" direction="in" name="y"/>
      <arg type="i" direction="in" name="width"/>
      <arg type="i" direction="in" name="height"/>
      <arg type="s" direction="in" name="color_hex"/>
      <arg type="s" direction="in" name="image_path"/>
      <arg type="b" direction="in" name="strict_above"/>
      <arg type="b" direction="out" name="ok"/>
    </method>
    <method name="BeginMotion">
      <arg type="s" direction="in" name="connector"/>
      <arg type="s" direction="out" name="stream"/>
    </method>
    <method name="PresentFrame">
      <arg type="as" direction="in" name="streams"/>
      <arg type="u" direction="in" name="width"/>
      <arg type="u" direction="in" name="height"/>
      <arg type="h" direction="in" name="buffer"/>
      <arg type="b" direction="out" name="ok"/>
    </method>
    <method name="ClearCurtains">
      <arg type="b" direction="out" name="ok"/>
    </method>
    <method name="ActiveConnectors">
      <arg type="as" direction="out" name="connectors"/>
    </method>
  </interface>
</node>`;

function sanitizeHexColor(raw) {
    if (typeof raw === 'string' && /^#[0-9a-fA-F]{6}$/.test(raw.trim())) {
        return raw.trim();
    }
    return '#101014';
}

function buildCurtainStyle(colorHex, imagePath) {
    const safeColor = sanitizeHexColor(colorHex);
    if (typeof imagePath === 'string' && imagePath.trim().length > 0) {
        const path = imagePath.trim();
        if (GLib.path_is_absolute(path) && GLib.file_test(path, GLib.FileTest.IS_REGULAR)) {
            const uri = Gio.File.new_for_path(path).get_uri();
            const escapedUri = uri.replace(/["'()\\]/g, '');
            return `background-color: ${safeColor}; background-image: url("${escapedUri}"); background-size: cover; background-position: center; background-repeat: no-repeat;`;
        }
    }
    return `background-color: ${safeColor};`;
}

export default class PerdeonCurtainExtension extends Extension {
    enable() {
        this._curtains = new Map(); // by owner and connector, so that instances do not meet
        this._watches = new Map();
        this._busOwnerId = 0;
        this._monitorsChangedId = Main.layoutManager.connect('monitors-changed',
            () => this._followMonitors());
        this._rescueId = 0;
        this._displayIds = ['window-entered-monitor', 'grab-op-end'].map(
            signal => global.display.connect(signal, () => this._rescueWindowsSoon()));
        this._dbusImpl = Gio.DBusExportedObject.wrapJSObject(DBUS_IFACE_XML, this);
        this._dbusImpl.export(Gio.DBus.session, OBJECT_PATH);
        this._busOwnerId = Gio.DBus.session.own_name(
            BUS_NAME,
            Gio.BusNameOwnerFlags.REPLACE,
            null,
            null,
        );
    }

    disable() {
        for (const key of [...this._curtains.keys()])
            this._dropCurtain(key);
        for (const owner of [...this._watches.keys()]) {
            this._dropOwner(owner);
        }
        if (this._monitorsChangedId) {
            Main.layoutManager.disconnect(this._monitorsChangedId);
            this._monitorsChangedId = 0;
        }
        this._displayIds.forEach(id => global.display.disconnect(id));
        this._displayIds = [];
        if (this._rescueId) {
            GLib.source_remove(this._rescueId);
            this._rescueId = 0;
        }
        if (this._busOwnerId) {
            Gio.DBus.session.unown_name(this._busOwnerId);
            this._busOwnerId = 0;
        }
        if (this._dbusImpl) {
            this._dbusImpl.unexport();
            this._dbusImpl = null;
        }
        this._curtains = null;
        this._watches = null;
    }

    Ping() {
        return EXT_VERSION;
    }

    // The asynchronous form is the only one that tells who is calling.
    SetCurtainAsync(params, invocation) {
        let ok = false;
        try {
            ok = this._setCurtain(invocation.get_sender(), ...params);
        } catch (e) {
            console.error(`Perdeon curtain: ${e.message}`);
        }
        invocation.return_value(new GLib.Variant('(b)', [ok]));
    }

    _setCurtain(owner, connector, x, y, width, height, colorHex, imagePath, strictAbove) {
        if (!connector || width <= 0 || height <= 0) {
            return false;
        }

        const index = this._monitorIndex(connector);
        const key = `${owner} ${connector}`;
        this._dropCurtain(key);
        if (index === null) {
            return false;
        }
        const wanted = { x, y, width, height };
        const onPrimary = index === Main.layoutManager.primaryIndex;
        // The monitor may have moved since the caller looked.
        ({ x, y, width, height } = Main.layoutManager.monitors[index] ?? wanted);
        // If it even became the primary one, for example by mirroring, the caller has to look again.
        const moved = Math.max(Math.abs(x - wanted.x), Math.abs(y - wanted.y),
            Math.abs(width - wanted.width), Math.abs(height - wanted.height));
        if (onPrimary && moved > 2) { // sizes are rounded at fractional scales
            return false;
        }

        const actor = new St.Widget({
            reactive: false,
            can_focus: false,
            x,
            y,
            width,
            height,
            style: buildCurtainStyle(colorHex, imagePath),
        });

        const isStrict = Boolean(strictAbove);
        if (isStrict) {
            Main.layoutManager.uiGroup.add_child(actor);
            Main.layoutManager.uiGroup.set_child_above_sibling(actor, null);
        } else if (Main.layoutManager._backgroundGroup) {
            Main.layoutManager._backgroundGroup.add_child(actor);
        } else {
            Main.layoutManager.uiGroup.insert_child_at_index(actor, 0);
        }

        this._curtains.set(key, { actor, owner, connector, onPrimary, isStrict, wanted });
        for (const [old, entry] of this._curtains) {
            if (entry.expiry && entry.connector === connector)
                this._dropCurtain(old);
        }
        this._watchOwner(owner);
        this._rescueWindowsSoon();
        return true;
    }

    BeginMotionAsync([connector], invocation) {
        const entry = this._curtains.get(`${invocation.get_sender()} ${connector}`);
        if (entry)
            entry.stream = GLib.uuid_string_random();
        invocation.return_value(new GLib.Variant('(s)', [entry?.stream ?? '']));
    }

    // One sealed memory file per frame, shared by outputs of the same size.
    // The owner and stream must still match when the asynchronous read finishes.
    async PresentFrameAsync([streams, width, height, handle], invocation) {
        const owner = invocation.get_sender();
        let input;
        let ok = false;
        try {
            const size = width * height * 4;
            if (!size || size > 4096 * 2160 * 4 || !streams.length || streams.length > 32)
                return;
            const targets = [...this._curtains.values()].filter(e =>
                e.owner === owner && e.stream && streams.includes(e.stream) &&
                e.wanted.width === width && e.wanted.height === height);
            if (targets.length !== streams.length || targets.some(e => e.busy))
                return;
            InputStream ??= GLib.check_version(2, 80, 0) === null
                ? (await import('gi://GioUnix')).default.InputStream : Gio.UnixInputStream;
            const fds = invocation.get_message().get_unix_fd_list();
            if (!fds || fds.get_length() !== 1 || handle !== 0)
                return;
            const fd = fds.get(handle);
            input = new InputStream({fd, close_fd: true});
            if (GLib.file_read_link(`/proc/self/fd/${fd}`) !== '/memfd:perdeon-frame (deleted)')
                return;
            const cancel = new Gio.Cancellable();
            for (const entry of targets)
                entry.busy = cancel;
            try {
                const bytes = await new Promise((resolve, reject) => {
                    input.read_bytes_async(size, GLib.PRIORITY_DEFAULT, cancel, (source, result) => {
                        try {
                            resolve(source.read_bytes_finish(result));
                        } catch (e) {
                            reject(e);
                        }
                    });
                });
                if (cancel.is_cancelled() || bytes.get_size() !== size)
                    return;
                for (const entry of targets) {
                    if (!streams.includes(entry.stream))
                        continue;
                    if (!entry.video) {
                        entry.video = new Clutter.Actor({reactive: false});
                        entry.video.add_constraint(new Clutter.BindConstraint({
                            source: entry.actor, coordinate: Clutter.BindCoordinate.SIZE,
                        }));
                        entry.actor.add_child(entry.video);
                        entry.video.content = St.ImageContent.new_with_preferred_size(width, height);
                    }
                    const args = [bytes, Cogl.PixelFormat.RGBA_8888, width, height, width * 4];
                    if (SHELL_MAJOR >= 48)
                        args.unshift(global.stage.context.get_backend().get_cogl_context());
                    entry.video.content.set_bytes(...args);
                }
                ok = true;
            } finally {
                for (const entry of targets)
                    entry.busy = null;
            }
        } catch (e) {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.error(`Perdeon frame: ${e.message}`);
        } finally {
            input?.close(null);
            invocation.return_value(new GLib.Variant('(b)', [ok]));
        }
    }

    // Index of the monitor behind a connector, null when it is unplugged or switched off and
    // undefined when this GNOME Shell cannot tell.
    _monitorIndex(connector) {
        const index = global.backend.get_monitor_manager?.()?.get_monitor_for_connector?.(connector);
        return index === undefined || Main.layoutManager.monitors[index] ? index : null;
    }

    _followMonitors() {
        for (const [key, { actor, connector, onPrimary }] of [...this._curtains]) {
            const index = this._monitorIndex(connector);
            const monitor = Main.layoutManager.monitors[index];
            // Mirroring puts the connector onto the primary monitor, which must never be covered.
            // Perdeon asks for a new curtain if it still wants one there.
            if (index === null || (index === Main.layoutManager.primaryIndex && !onPrimary)) {
                this._dropCurtain(key);
            } else if (monitor) {
                actor.set_position(monitor.x, monitor.y);
                actor.set_size(monitor.width, monitor.height);
            }
        }
    }

    // Behind a strict curtain a window is lost for the user. GNOME puts maximized ones there when a
    // mirror ends, and a window can be dragged there.
    _rescueWindowsSoon() {
        if (this._rescueId || ![...this._curtains.values()].some(c => c.isStrict)) {
            return;
        }
        this._rescueId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._rescueId = 0;
            // While the user drags a window, the end of the drag asks again.
            if (!global.display.is_grabbed?.()) {
                this._rescueWindows();
            }
            return GLib.SOURCE_REMOVE;
        });
    }

    _rescueWindows() {
        const primary = Main.layoutManager.primaryIndex;
        const covered = [...this._curtains.values()]
            .filter(c => c.isStrict && !c.onPrimary)
            .map(c => this._monitorIndex(c.connector))
            .filter(index => Number.isInteger(index) && index !== primary);
        for (const actor of global.get_window_actors()) {
            const win = actor.get_meta_window();
            if (win && RESCUED_TYPES.includes(win.get_window_type())
                && covered.includes(win.get_monitor())) {
                win.move_to_monitor(primary);
            }
        }
    }

    // A daemon that was killed cannot clear its curtains itself.
    _watchOwner(owner) {
        if (!owner || this._watches.has(owner)) {
            return;
        }
        this._watches.set(owner, Gio.DBus.session.watch_name(owner, Gio.BusNameWatcherFlags.NONE,
            null, () => this._dropOwner(owner, true)));
    }

    _dropOwner(owner, crashed = false) {
        for (const [key, entry] of [...this._curtains]) {
            if (entry.owner === owner) {
                if (crashed && entry.isStrict && !entry.onPrimary) {
                    // Bound the handoff so an absent service cannot strand a black monitor.
                    entry.busy?.cancel();
                    entry.stream = null;
                    entry.video?.destroy();
                    entry.actor.style = 'background-color: black;';
                    entry.expiry = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 2000, () => {
                        entry.expiry = 0;
                        this._dropCurtain(key);
                        return GLib.SOURCE_REMOVE;
                    });
                } else {
                    this._dropCurtain(key);
                }
            }
        }
        const id = this._watches.get(owner);
        if (id) {
            Gio.DBus.session.unwatch_name(id);
            this._watches.delete(owner);
        }
    }

    _dropCurtain(key) {
        const entry = this._curtains.get(key);
        if (entry) {
            this._removeActor(entry);
            this._curtains.delete(key);
        }
    }

    // Callers see and remove only their own curtains: another Perdeon may be running.
    ClearCurtainsAsync(_params, invocation) {
        this._dropOwner(invocation.get_sender());
        invocation.return_value(new GLib.Variant('(b)', [true]));
    }

    ActiveConnectorsAsync(_params, invocation) {
        const own = [...this._curtains.values()].filter(c => c.owner === invocation.get_sender());
        invocation.return_value(new GLib.Variant('(as)', [own.map(c => c.connector).sort()]));
    }

    _removeActor(entry) {
        entry.busy?.cancel();
        entry.stream = null;
        if (entry.expiry)
            GLib.source_remove(entry.expiry);
        try {
            const parent = entry.actor.get_parent();
            if (parent) {
                parent.remove_child(entry.actor);
            }
            entry.actor.destroy();
        } catch (_e) {
            // Actor may already be torn down during Shell shutdown.
        }
    }
}
