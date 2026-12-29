// Runs inside GNOME Shell. It tells Mistle where every window is and keeps Mistle's own windows,
// the layers it draws on, in their place: over the others, under the pointer, out of every list.

const BUS = "app.getmistle.mistle";
const PATH = "/app/getmistle/mistle/Windows";
const FACE = "app.getmistle.mistle.Windows";
const LAYER = "app.getmistle.mistle.layer";
const SHELL = "app.getmistle.mistle.Gnome";
const SERVES = `<node><interface name="${SHELL}">
    <method name="Launch"><arg type="as" direction="in"/></method>
</interface></node>`;
// The pointer is told of this often, in milliseconds.
const BEAT = 16;

const isOurs = w => w.get_wm_class() === LAYER;

function kind(w) {
    switch (w.get_window_type()) {
        case Meta.WindowType.DESKTOP:
            return "desktop";
        case Meta.WindowType.DOCK:
            return "dock";
        case Meta.WindowType.NORMAL:
        case Meta.WindowType.DIALOG:
        case Meta.WindowType.MODAL_DIALOG:
        case Meta.WindowType.UTILITY:
            if (w.is_skip_taskbar() && w.get_window_type() === Meta.WindowType.NORMAL) return "other";
            return w.is_above() ? "above" : "app";
        default:
            return "other";
    }
}

class Mistle {
    enable() {
        this._heard = [];
        this._watched = new Map();
        this._names = new Map();
        this._clients = [];
        this._listener = 0;
        this._moving = null;
        this._timer = 0;
        this._pointer = null;
        this._there = false;
        this._serves = Gio.DBusExportedObject.wrapJSObject(SERVES, this);
        this._serves.export(Gio.DBus.session, "/app/getmistle/mistle/Gnome");
        this._owned = Gio.DBus.session.own_name(SHELL, Gio.BusNameOwnerFlags.NONE, null, null);
        this._bus = Gio.DBus.session.watch_name(
            BUS,
            Gio.BusNameWatcherFlags.NONE,
            () => this._arrive(),
            () => this._leave(),
        );
        this._hear(global.display, "window-created", (_, w) => this._meet(w));
        for (const actor of global.get_window_actors()) this._meet(actor.meta_window);
    }

    disable() {
        this._leave();
        Gio.DBus.session.unwatch_name(this._bus);
        Gio.DBus.session.unown_name(this._owned);
        this._serves.unexport();
        for (const [object, id] of this._heard) object.disconnect(id);
        for (const [w, ids] of this._watched) for (const id of ids) w.disconnect(id);
        this._heard = [];
        this._watched.clear();
    }

    _hear(object, signal, then) {
        this._heard.push([object, object.connect(signal, then)]);
    }

    // Before GNOME 49 only the program's launcher may take its windows out of the lists.
    Launch(argv) {
        const launcher = Gio.SubprocessLauncher.new(Gio.SubprocessFlags.NONE);
        let client;
        try {
            client = Meta.WaylandClient.new(global.context, launcher);
        } catch {
            client = Meta.WaylandClient.new(launcher);
        }
        client.spawnv(global.display, argv);
        this._clients.push(client);
    }

    _call(method, value) {
        if (!this._there) return;
        Gio.DBus.session.call(
            BUS,
            PATH,
            FACE,
            method,
            new GLib.Variant("(s)", [JSON.stringify(value)]),
            null,
            Gio.DBusCallFlags.NO_AUTO_START,
            -1,
            null,
            null,
        );
    }

    _arrive() {
        this._there = true;
        this._listener = Gio.DBus.session.signal_subscribe(
            BUS,
            FACE,
            "Follow",
            PATH,
            null,
            Gio.DBusSignalFlags.NONE,
            (...said) => this._follow(said[5].deepUnpack()[0]),
        );
        const all = () => this._all();
        this._life = [
            [global.display, "restacked"],
            [global.display, "notify::focus-window"],
            [global.display, "workareas-changed"],
            [global.display, "in-fullscreen-changed"],
            [global.workspace_manager, "active-workspace-changed"],
        ].map(([object, signal]) => [object, object.connect(signal, all)]);
        this._life.push(
            [
                Main.layoutManager,
                Main.layoutManager.connect("monitors-changed", () => this._look()),
            ],
            [
                global.display,
                global.display.connect("grab-op-begin", (...of) => {
                    this._moving = of.find(o => o instanceof Meta.Window) ?? null;
                    all();
                }),
            ],
            [
                global.display,
                global.display.connect("grab-op-end", () => {
                    this._moving = null;
                    all();
                }),
            ],
        );
        this._look();
    }

    _leave() {
        if (!this._there) return;
        this._there = false;
        this._follow(false);
        Gio.DBus.session.signal_unsubscribe(this._listener);
        for (const [object, id] of this._life) object.disconnect(id);
    }

    // Learns which connector is where.
    _look() {
        Gio.DBus.session.call(
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            "org.gnome.Mutter.DisplayConfig",
            "GetCurrentState",
            null,
            null,
            Gio.DBusCallFlags.NONE,
            -1,
            null,
            (bus, answer) => {
                const [, , logical, properties] = bus.call_finish(answer).recursiveUnpack();
                // In this mode GNOME counts pixels, and its clients count points.
                this._physical = properties["layout-mode"] !== 1;
                this._names = new Map(logical.map(l => [`${l[0]} ${l[1]}`, l[5][0][0]]));
                for (const w of this._watched.keys()) if (isOurs(w)) this._put(w);
                this._all();
            },
        );
    }

    _screens() {
        return Main.layoutManager.monitors.map((m, i) => ({
            name: this._names.get(`${m.x} ${m.y}`) ?? "",
            index: i,
            frame: m,
            scale: this._physical ? global.display.get_monitor_scale(i) : 1,
        }));
    }

    _points(w) {
        const f = w.get_frame_rect();
        const scale = this._physical ? global.display.get_monitor_scale(w.get_monitor()) : 1;
        return [f.x, f.y, f.width, f.height].map(n => n / scale);
    }

    _describe(w) {
        const [x, y, width, height] = this._points(w);
        return {
            id: String(w.get_id()),
            pid: Math.max(w.get_pid(), 0),
            kind: kind(w),
            class: w.get_wm_class() ?? "",
            x,
            y,
            w: width,
            h: height,
            fullscreen: w.is_fullscreen(),
            minimized: w.minimized,
            hidden: false,
            here: w.located_on_workspace(global.workspace_manager.get_active_workspace()),
            active: w.has_focus(),
            moving: w === this._moving,
            t: Date.now(),
        };
    }

    _all() {
        const windows = global.get_window_actors().map(actor => actor.meta_window);
        this._call("Windows", {
            activity: "",
            screens: this._screens().map(({ name, index, frame, scale }) => {
                const a = Main.layoutManager.getWorkAreaForMonitor(index);
                return {
                    name,
                    x: frame.x / scale,
                    y: frame.y / scale,
                    w: frame.width / scale,
                    h: frame.height / scale,
                    area: [a.x, a.y, a.width, a.height].map(n => n / scale),
                };
            }),
            windows: windows.filter(w => !isOurs(w)).map(w => this._describe(w)),
            t: Date.now(),
        });
    }

    _meet(w) {
        const ids = [];
        this._watched.set(w, ids);
        const moved = () => (isOurs(w) ? this._put(w) : this._call("Frame", this._describe(w)));
        ids.push(
            w.connect("position-changed", moved),
            w.connect("size-changed", moved),
            w.connect("notify::minimized", () => this._all()),
            w.connect("workspace-changed", () => this._all()),
            w.connect("unmanaged", () => {
                this._watched.delete(w);
                this._all();
            }),
            w.connect("notify::wm-class", () => this._take(w)),
        );
        this._take(w);
        this._all();
    }

    // Makes one of Mistle's windows a layer.
    _take(w) {
        if (!isOurs(w) || w._mistle) return;
        w._mistle = true;
        const before = global.display.focus_window;
        if (w.hide_from_window_list) {
            w.hide_from_window_list();
            w.set_type(Meta.WindowType.DOCK);
        } else {
            const client = this._clients.find(c => c.owns_window(w));
            client?.hide_from_window_list(w);
            if (client?.make_dock) client.make_dock(w);
            else {
                w.make_above();
                // GNOME gives the keyboard to every new window.
                const id = global.display.connect("notify::focus-window", () => {
                    if (global.display.focus_window === w)
                        before?.focus(global.display.get_current_time_roundtrip());
                });
                w.connect("unmanaged", () => global.display.disconnect(id));
            }
        }
        w.stick();
        this._put(w);
        const actor = w.get_compositor_private();
        if (actor) Main.wm.skipNextEffect(actor);
    }

    _put(w) {
        const [, top, name] = /^\w+ (\d+) (.*)$/.exec(w.get_title() ?? "") ?? [];
        const screen = this._screens().find(s => s.name === name);
        if (!screen) return;
        const [x, y] = [screen.frame.x, screen.frame.y + Number(top) * screen.scale];
        const away = () => {
            const now = w.get_frame_rect();
            return now.x !== x || now.y !== y;
        };
        if (!away() || w._mistleMoves) return;
        // Older GNOMEs finish their own move after this and would undo it.
        w._mistleMoves = GLib.idle_add(GLib.PRIORITY_HIGH, () => {
            w._mistleMoves = 0;
            if (this._watched.has(w) && away()) w.move_frame(true, x, y);
            return GLib.SOURCE_REMOVE;
        });
    }

    _follow(on) {
        if (this._timer) GLib.source_remove(this._timer);
        this._timer = 0;
        this._pointer = null;
        if (!on) return;
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, BEAT, () => {
            const [x, y] = global.get_pointer();
            if (this._pointer?.[0] !== x || this._pointer?.[1] !== y) {
                this._pointer = [x, y];
                const screens = this._screens();
                const on = screens.find(
                    ({ frame: f }) =>
                        x >= f.x && y >= f.y && x < f.x + f.width && y < f.y + f.height,
                );
                this._call("Pointer", [x, y].map(n => n / (on?.scale ?? 1)));
            }
            return GLib.SOURCE_CONTINUE;
        });
    }
}
