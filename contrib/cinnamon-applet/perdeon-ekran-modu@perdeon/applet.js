const Applet = imports.ui.applet;
const PopupMenu = imports.ui.popupMenu;
const Gio = imports.gi.Gio;
const GLib = imports.gi.GLib;

const DBUS_NAME = "tr.perdeon.PerDeon";
const DBUS_PATH = "/tr/perdeon/PerDeon";
const DBUS_IFACE = `
<node>
  <interface name="tr.perdeon.PerDeon">
    <method name="SetMode">
      <arg type="s" name="mode" direction="in"/>
    </method>
    <method name="GetStatus">
      <arg type="s" name="status_json" direction="out"/>
    </method>
    <method name="Toggle">
      <arg type="s" name="mode" direction="out"/>
    </method>
    <method name="Reload"/>
    <method name="Quit"/>
    <property name="Mode" type="s" access="read"/>
    <property name="Auto" type="b" access="read"/>
    <property name="Version" type="s" access="read"/>
    <signal name="ModeChanged">
      <arg type="s" name="mode"/>
    </signal>
  </interface>
</node>
`;

const PerdeonProxy = Gio.DBusProxy.makeProxyWrapper(DBUS_IFACE);

function isTurkishLocale() {
    try {
        const langs = GLib.get_language_names();
        return langs.length > 0 && String(langs[0]).toLowerCase().startsWith("tr");
    } catch (_e) {
        return false;
    }
}

const USE_TR = isTurkishLocale();
const t = (tr, en) => (USE_TR ? tr : en);

class PerdeonApplet extends Applet.IconApplet {
    constructor(metadata, orientation, panelHeight, instanceId) {
        super(orientation, panelHeight, instanceId);

        this._metadata = metadata;
        this._proxy = null;
        this._signalId = 0;
        this._propSignalId = 0;
        this._nameWatchId = 0;
        this._online = false;
        this._destroyed = false;
        this._connectGen = 0;
        this._mode = "poster";
        this._auto = true;

        this.set_applet_icon_path(`${metadata.path}/icon.png`);
        this.set_applet_tooltip(t("Perdeon — Bağlanıyor...", "Perdeon — Connecting..."));

        this.menuManager = new PopupMenu.PopupMenuManager(this);
        this.menu = new Applet.AppletPopupMenu(this, orientation);
        this.menuManager.addMenu(this.menu);

        this._buildMenu();
        this._watchDaemon();
    }

    _buildMenu() {
        this._statusItem = new PopupMenu.PopupMenuItem(
            t("Durum: Bağlanıyor...", "Status: Connecting..."),
            { reactive: false }
        );
        this.menu.addMenuItem(this._statusItem);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        this._itemPoster = new PopupMenu.PopupMenuItem(t("Poster (Perde)", "Poster (Curtain)"));
        this._itemPoster.connect("activate", () => this._setMode("poster"));
        this.menu.addMenuItem(this._itemPoster);

        this._itemMirror = new PopupMenu.PopupMenuItem(t("Ayna (Yansıtma)", "Mirror"));
        this._itemMirror.connect("activate", () => this._setMode("mirror"));
        this.menu.addMenuItem(this._itemMirror);

        this._itemAuto = new PopupMenu.PopupMenuItem(t("Otomatik", "Automatic"));
        this._itemAuto.connect("activate", () => this._setMode("auto"));
        this.menu.addMenuItem(this._itemAuto);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        this._itemReload = new PopupMenu.PopupMenuItem(t("Yeniden çiz", "Reload"));
        this._itemReload.connect("activate", () => this._reload());
        this.menu.addMenuItem(this._itemReload);

        this._itemSettings = new PopupMenu.PopupMenuItem(t("Ayarlar...", "Settings..."));
        this._itemSettings.connect("activate", () => this._openSettings());
        this.menu.addMenuItem(this._itemSettings);
    }

    _watchDaemon() {
        this._nameWatchId = Gio.bus_watch_name(
            Gio.BusType.SESSION,
            DBUS_NAME,
            Gio.BusNameWatcherFlags.NONE,
            () => this._connectProxy(),
            () => this._onDaemonOffline()
        );
    }

    _connectProxy() {
        if (this._destroyed) return;
        this._disconnectProxy();
        const gen = ++this._connectGen;
        new PerdeonProxy(
            Gio.DBus.session,
            DBUS_NAME,
            DBUS_PATH,
            (proxy, err) => {
                if (this._destroyed || gen !== this._connectGen) {
                    return;
                }
                if (err) {
                    global.logError(`Perdeon proxy hatası: ${err}`);
                    this._onDaemonOffline();
                    return;
                }
                this._proxy = proxy;
                this._online = true;

                this._signalId = this._proxy.connectSignal("ModeChanged", (_p, _sender, [mode]) => {
                    if (this._destroyed) return;
                    this._mode = mode;
                    this._refreshState();
                });

                this._propSignalId = this._proxy.connect("g-properties-changed", () => {
                    if (this._destroyed) return;
                    this._refreshState();
                });

                this._refreshState();
            }
        );
    }

    _disconnectProxy() {
        if (this._proxy) {
            if (this._signalId) {
                this._proxy.disconnectSignal(this._signalId);
                this._signalId = 0;
            }
            if (this._propSignalId) {
                this._proxy.disconnect(this._propSignalId);
                this._propSignalId = 0;
            }
            this._proxy = null;
        }
    }

    _onDaemonOffline() {
        this._disconnectProxy();
        this._online = false;
        this._updateUi();
    }

    _refreshState() {
        if (this._destroyed || !this._proxy) {
            if (!this._destroyed) this._updateUi();
            return;
        }
        const gen = this._connectGen;
        this._proxy.GetStatusRemote((result, err) => {
            if (this._destroyed || gen !== this._connectGen) {
                return;
            }
            if (err) {
                this._onDaemonOffline();
                return;
            }
            try {
                const parsed = JSON.parse(result[0]);
                this._mode = parsed.mode || "poster";
                this._auto = Boolean(parsed.auto);
                this._online = true;
            } catch (parseErr) {
                global.logError(`Perdeon durum JSON hatası: ${parseErr}`);
            }
            this._updateUi();
        });
    }

    _updateUi() {
        if (!this._online) {
            this.set_applet_tooltip(t("Perdeon çalışmıyor", "Perdeon is stopped"));
            this._statusItem.label.set_text(
                t("Durum: Perdeon servisi kapalı", "Status: Service stopped")
            );
            this._itemPoster.setShowDot(false);
            this._itemMirror.setShowDot(false);
            this._itemAuto.setShowDot(false);
            this._itemPoster.setSensitive(false);
            this._itemMirror.setSensitive(false);
            this._itemAuto.setSensitive(false);
            this._itemReload.setSensitive(false);
            return;
        }

        const modeLabel = this._mode === "mirror" ? t("Ayna", "Mirror") : t("Poster", "Poster");
        const ctrlLabel = this._auto ? t("Otomatik", "Auto") : t("Manuel", "Manual");

        this.set_applet_tooltip(`Perdeon: ${modeLabel} (${ctrlLabel})`);
        this._statusItem.label.set_text(`${t("Durum", "Status")}: ${modeLabel} (${ctrlLabel})`);

        this._itemPoster.setSensitive(true);
        this._itemMirror.setSensitive(true);
        this._itemAuto.setSensitive(true);
        this._itemReload.setSensitive(true);

        this._itemAuto.setShowDot(this._auto);
        this._itemPoster.setShowDot(!this._auto && this._mode === "poster");
        this._itemMirror.setShowDot(!this._auto && this._mode === "mirror");
    }

    _setMode(mode) {
        if (!this._proxy) return;
        this._proxy.SetModeRemote(mode, (_res, err) => {
            if (err) {
                global.logError(`Perdeon SetMode(${mode}) hatası: ${err}`);
            } else {
                this._refreshState();
            }
        });
    }

    _reload() {
        if (!this._proxy) return;
        this._proxy.ReloadRemote((_res, err) => {
            if (err) {
                global.logError(`Perdeon Reload hatası: ${err}`);
            } else {
                this._refreshState();
            }
        });
    }

    _openSettings() {
        const pathBin = GLib.find_program_in_path("perdeon");
        const localBin = GLib.build_filenamev([GLib.get_home_dir(), ".local", "bin", "perdeon"]);
        const bin = pathBin
            ? pathBin
            : GLib.file_test(localBin, GLib.FileTest.IS_EXECUTABLE)
              ? localBin
              : "perdeon";
        try {
            GLib.spawn_async(null, [bin, "settings"], null, GLib.SpawnFlags.SEARCH_PATH, null);
        } catch (err) {
            global.logError(`Perdeon ayar penceresi açılamadı: ${err}`);
        }
    }

    on_applet_clicked() {
        if (!this._online || !this._proxy) {
            this._connectProxy();
        } else {
            this._refreshState();
        }
        this.menu.toggle();
    }

    on_applet_removed_from_panel() {
        this._destroyed = true;
        this._connectGen++;
        this._disconnectProxy();
        if (this._nameWatchId) {
            Gio.bus_unwatch_name(this._nameWatchId);
            this._nameWatchId = 0;
        }
    }
}

function main(metadata, orientation, panelHeight, instanceId) {
    return new PerdeonApplet(metadata, orientation, panelHeight, instanceId);
}
