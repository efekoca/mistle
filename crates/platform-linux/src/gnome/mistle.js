// Runs inside GNOME Shell. It tells Mistle where every window is, keeps Mistle's own windows, the
// layers it draws on, in their place, and shows its menu in the top bar.

const VERSION = 1;
const BUS = "app.getmistle.mistle";
const PATH = "/app/getmistle/mistle/Windows";
const FACE = "app.getmistle.mistle.Windows";
const LAYER = "app.getmistle.mistle.layer";
const SERVES = `<node><interface name="app.getmistle.mistle.Gnome">
    <method name="Hello"><arg type="u" direction="out"/><arg type="b" direction="out"/></method>
    <method name="Launch"/>
</interface></node>`;
// The pointer is looked for this often, in milliseconds, and less often once it rests.
const BEAT = 16;
const REST = 100;

// While no screen is connected.
const NOWHERE = { x: 0, y: 0, scale: 1, frame: { x: 0, y: 0 } };

const isOurs = w => w.get_wm_class() === LAYER;
const isFront = w => (w.get_title() ?? "").startsWith("front ");
// Since GNOME 49 anyone may change a window; before, only who launched its program.
const isFree = () => "hide_from_window_list" in Meta.Window.prototype;

function kind(w) {
    switch (w.get_window_type()) {
        case Meta.WindowType.DESKTOP:
            return "desktop";
        case Meta.WindowType.DOCK:
            return "dock";
        case Meta.WindowType.NORMAL:
            if (w.is_skip_taskbar()) return "other";
        // Falls through.
        case Meta.WindowType.DIALOG:
        case Meta.WindowType.MODAL_DIALOG:
        case Meta.WindowType.UTILITY:
            return w.is_above() ? "above" : "app";
        default:
            return "other";
    }
}

// The backs of docks, which draw themselves like GNOME's own.
function dashes(actor) {
    if (actor.has_style_class_name?.("dash-background")) return [actor];
    return actor.get_children().flatMap(dashes);
}

class Mistle {
    enable() {
        // They outlive the lock screen, which turns extensions off.
        this._clients ??= [];
        this._watched = new Map();
        this._layers = new Set();
        this._names = new Map();
        this._last = null;
        this._moving = null;
        this._there = false;
        this._serves = Gio.DBusExportedObject.wrapJSObject(SERVES, this);
        this._serves.export(Gio.DBus.session, "/app/getmistle/mistle/Gnome");
        this._bus = Gio.DBus.session.watch_name(
            BUS,
            Gio.BusNameWatcherFlags.NONE,
            () => this._arrive(),
            () => this._leave(),
        );
        this._heard = [
            [global.display, "window-created", (_, w) => this._meet(w)],
            [global.display, "notify::focus-window", () => this._focused()],
            [global.display, "restacked", () => this._stack()],
        ].map(([object, signal, then]) => [object, object.connect(signal, then)]);
        for (const actor of global.get_window_actors()) this._meet(actor.meta_window);
        this._begin();
    }

    disable() {
        this._call("Here", false);
        this._leave();
        Gio.DBus.session.unwatch_name(this._bus);
        this._serves.unexport();
        for (const [object, id] of this._heard) object.disconnect(id);
        for (const [w, { ids, move }] of this._watched) {
            for (const id of ids) w.disconnect(id);
            if (move) GLib.source_remove(move);
        }
        this._watched.clear();
        this._layers.clear();
        this._last = this._moving = null;
    }

    // Starts Mistle if it asked for that before the user logged out for the extension's sake.
    _begin() {
        try {
            this.Launch();
        } catch (e) {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND)) console.warn(`Mistle: ${e}`);
        }
    }

    // Which extension this is, and whether it has to start Mistle to know its windows.
    Hello() {
        return [VERSION, !isFree()];
    }

    // Starts what Mistle has written down, in a file so that nobody else on the bus has a say in it.
    Launch() {
        const path = GLib.build_filenamev([GLib.get_user_config_dir(), "mistle", "to-start"]);
        const note = Gio.File.new_for_path(path);
        const [, text] = note.load_contents(null);
        note.delete(null);
        const argv = JSON.parse(new TextDecoder().decode(text));
        const launcher = Gio.SubprocessLauncher.new(Gio.SubprocessFlags.NONE);
        if (isFree()) {
            launcher.spawnv(argv);
            return;
        }
        const context = parseInt(PACKAGE_VERSION) < 44 ? [] : [global.context];
        const client = Meta.WaylandClient.new(...context, launcher);
        client.spawnv(global.display, argv);
        this._clients = [...this._clients.slice(-3), client];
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
            "Say",
            PATH,
            null,
            Gio.DBusSignalFlags.NONE,
            (...said) => {
                const [topic, value] = said[5].deepUnpack();
                this._hear(topic, JSON.parse(value));
            },
        );
        const soon = () => this._soon();
        const moving = w => {
            this._moving = w;
            this._soon();
        };
        this._life = [
            [global.display, "workareas-changed", soon],
            [global.display, "in-fullscreen-changed", soon],
            [global.workspace_manager, "active-workspace-changed", soon],
            [global.workspace_manager, "showing-desktop-changed", soon],
            [Main.layoutManager, "monitors-changed", () => this._look()],
            [Main.overview, "hidden", () => this._hideShell()],
            [
                global.display,
                "grab-op-begin",
                (...of) => moving(of.find(o => o instanceof Meta.Window) ?? null),
            ],
            [global.display, "grab-op-end", () => moving(null)],
        ].map(([object, signal, then]) => [object, object.connect(signal, then)]);
        this._call("Here", true);
        this._look();
    }

    _leave() {
        if (!this._there) return;
        this._there = false;
        this._follow(false);
        this._watchIdle(0);
        this._showAll({});
        this._show(null);
        if (this._due) GLib.source_remove(this._due);
        this._due = 0;
        Gio.DBus.session.signal_unsubscribe(this._listener);
        for (const [object, id] of this._life) object.disconnect(id);
    }

    _hear(topic, value) {
        if (topic === "follow") this._follow(value);
        else if (topic === "idle") this._watchIdle(value);
        else if (topic === "menu") this._show(value);
        else if (topic === "away") value.windows ? this._hideAll(value) : this._showAll(value);
        // GNOME does so after every layout, and this one is over nothing.
        else if (topic === "look") Main.layoutManager.dummyCursor.queue_relayout();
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
                if (!this._there) return;
                const [, , logical, properties] = bus.call_finish(answer).recursiveUnpack();
                // In this mode GNOME counts pixels, and its clients count points.
                this._physical = properties["layout-mode"] !== 1;
                this._names = new Map(logical.map(l => [`${l[0]} ${l[1]}`, l[5][0][0]]));
                for (const w of this._layers) this._put(w);
                this._soon();
            },
        );
    }

    // Where the screens are in points. Where these differ in size from screen to screen, each
    // keeps its corner, so that none lies over another.
    _screens() {
        const { monitors } = Main.layoutManager;
        const scales = monitors.map((_, i) =>
            this._physical ? global.display.get_monitor_scale(i) : 1,
        );
        const even = scales.every(scale => scale === scales[0]);
        return monitors.map((frame, index) => {
            const scale = scales[index];
            const [x, y] = [frame.x, frame.y].map(n => (even ? n / scale : n));
            const name = this._names.get(`${frame.x} ${frame.y}`) ?? "";
            return { name, index, frame, scale, x, y };
        });
    }

    _points(screen, { x, y, width, height }) {
        const { frame, scale } = screen;
        return {
            x: screen.x + (x - frame.x) / scale,
            y: screen.y + (y - frame.y) / scale,
            w: width / scale,
            h: height / scale,
        };
    }

    _describe(w, screens = this._screens()) {
        const screen = screens[w.get_monitor()] ?? screens[0] ?? NOWHERE;
        return {
            id: String(w.get_id()),
            pid: Math.max(w.get_pid(), 0),
            kind: kind(w),
            class: w.get_wm_class() ?? "",
            ...this._points(screen, w.get_frame_rect()),
            fullscreen: w.is_fullscreen(),
            minimized: w.minimized,
            // While the desktop is shown.
            hidden: !w.minimized && !w.showing_on_its_workspace(),
            here: w.located_on_workspace(global.workspace_manager.get_active_workspace()),
            active: w.has_focus(),
            moving: w === this._moving,
            t: Date.now(),
        };
    }

    // The dock along the bottom of `screen`. It is no window but a part of the shell.
    _dock(screen, area) {
        const { frame } = screen;
        const bottom = frame.y + frame.height;
        const top = area.y + area.height;
        if (top >= bottom) return [];
        const places = (Main.layoutManager._trackedActors ?? [])
            .filter(({ affectsStruts, actor }) => affectsStruts && actor.visible)
            .flatMap(({ actor }) => dashes(actor))
            .map(dash => [...dash.get_transformed_position(), ...dash.get_transformed_size()])
            .filter(([x, y, w, h]) => x >= frame.x && x < frame.x + frame.width && y + h > top && w > h);
        // Any other panel fills the edge.
        const [x, y, width, height] = places[0] ?? [frame.x, top, frame.width, bottom - top];
        const gap = Math.max(bottom - y - height, 0) / screen.scale;
        return [
            {
                id: `dock ${screen.index}`,
                pid: 0,
                kind: "dock",
                ...this._points(screen, { x, y, width, height: bottom - y }),
                gap,
                fullscreen: false,
                minimized: false,
                here: true,
                moving: false,
            },
        ];
    }

    _soon() {
        if (this._due || !this._there) return;
        this._due = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._due = 0;
            this._all();
            return GLib.SOURCE_REMOVE;
        });
    }

    _all() {
        const screens = this._screens();
        const docks = [];
        const told = screens.map(screen => {
            const area = Main.layoutManager.getWorkAreaForMonitor(screen.index);
            docks.push(...this._dock(screen, area));
            const { x, y, w, h } = this._points(screen, screen.frame);
            const free = this._points(screen, area);
            return { name: screen.name, x, y, w, h, area: [free.x, free.y, free.w, free.h] };
        });
        // One that closes keeps its picture for a moment.
        const windows = global
            .get_window_actors()
            .map(actor => actor.meta_window)
            .filter(w => this._watched.has(w) && !isOurs(w))
            .map(w => this._describe(w, screens));
        this._call("Windows", { screens: told, windows: [...windows, ...docks], t: Date.now() });
    }

    _meet(w) {
        if (this._watched.has(w)) return;
        const moved = () => (isOurs(w) ? this._put(w) : this._call("Frame", this._describe(w)));
        const soon = () => this._soon();
        const signals = [
            ["position-changed", moved],
            ["size-changed", moved],
            ["notify::minimized", soon],
            ["notify::above", soon],
            ["workspace-changed", soon],
            ["notify::wm-class", () => this._take(w)],
            // From here on it must not get the keyboard back.
            [
                "unmanaging",
                () => {
                    this._forget(w);
                    this._soon();
                },
            ],
        ];
        const ids = signals.map(([signal, then]) => w.connect(signal, then));
        this._watched.set(w, { ids, move: 0 });
        this._take(w);
        this._soon();
    }

    _forget(w) {
        const { ids, move } = this._watched.get(w);
        for (const id of ids) w.disconnect(id);
        if (move) GLib.source_remove(move);
        this._watched.delete(w);
        this._layers.delete(w);
        if (this._last === w) this._last = null;
        if (this._moving === w) this._moving = null;
    }

    // Makes one of Mistle's windows a layer: over the others, or right above the desktop.
    _take(w) {
        if (!isOurs(w) || this._layers.has(w)) return;
        this._layers.add(w);
        const { DESKTOP, DOCK, NORMAL } = Meta.WindowType;
        if (isFree()) {
            w.hide_from_window_list();
            w.set_type(isFront(w) ? DOCK : DESKTOP);
        } else if (w.get_window_type() === NORMAL) {
            const client = this._clients.find(c => c.owns_window(w));
            client?.hide_from_window_list(w);
            // These came with GNOME 46 and 45.
            if (isFront(w)) client?.make_dock?.(w);
            else client?.make_desktop?.(w);
        }
        w.stick();
        this._put(w);
        const actor = w.get_compositor_private();
        if (actor) Main.wm.skipNextEffect(actor);
        this._stack();
    }

    _put(w) {
        const known = this._watched.get(w);
        const [, top, name] = /^\w+ (\d+) (.*)$/.exec(w.get_title() ?? "") ?? [];
        const screen = this._screens().find(s => s.name === name);
        if (!known || !screen) return;
        const [x, y] = [screen.frame.x, screen.frame.y + Number(top) * screen.scale];
        const away = () => {
            const now = w.get_frame_rect();
            return now.x !== x || now.y !== y;
        };
        if (!away() || known.move) return;
        // Older GNOMEs finish their own move after this and would undo it.
        known.move = GLib.idle_add(GLib.PRIORITY_HIGH, () => {
            known.move = 0;
            if (away()) w.move_frame(true, x, y);
            return GLib.SOURCE_REMOVE;
        });
    }

    // Keeps the layers in their order where GNOME takes them for windows. Holding them above the
    // others for good would have every new window open behind.
    _stack() {
        this._soon();
        const windows = global.get_window_actors().map(actor => actor.meta_window);
        for (const w of this._layers) {
            const at = windows.indexOf(w);
            const other = o => !isOurs(o) && o.get_layer() === w.get_layer();
            if (at < 0 || w.get_window_type() === Meta.WindowType.DOCK) continue;
            if (!isFront(w)) {
                if (windows.slice(0, at).some(other)) w.lower();
            } else if (windows.slice(at + 1).some(other)) w.raise();
        }
    }

    // Older GNOMEs give the keyboard to every window, also to ours.
    _focused() {
        this._soon();
        const w = global.display.focus_window;
        if (!w || !isOurs(w)) {
            this._last = w ?? this._last;
            return;
        }
        const workspace = global.workspace_manager.get_active_workspace();
        const fits = o =>
            this._watched.has(o) &&
            !isOurs(o) &&
            !o.minimized &&
            o.located_on_workspace(workspace);
        const others = global.display.get_tab_list(Meta.TabList.NORMAL_ALL, workspace);
        const next = [this._last, ...others].find(fits);
        const time = global.display.get_current_time_roundtrip();
        if (next) next.focus(time);
        else global.display.unset_input_focus(time);
    }

    _follow(on) {
        if (this._timer) GLib.source_remove(this._timer);
        this._timer = 0;
        if (!on) return;
        let [was, rests] = [[], 0];
        const look = () => {
            const [x, y] = global.get_pointer();
            rests = x === was[0] && y === was[1] ? rests + 1 : 0;
            if (!rests) {
                was = [x, y];
                const screens = this._screens();
                const under = ({ frame: f }) =>
                    x >= f.x && y >= f.y && x < f.x + f.width && y < f.y + f.height;
                const screen = screens.find(under) ?? screens[0];
                const at = screen && this._points(screen, { x, y, width: 0, height: 0 });
                if (at) this._call("Pointer", [at.x, at.y]);
            }
            const wait = rests < 60 ? BEAT : REST;
            this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, wait, look);
            return GLib.SOURCE_REMOVE;
        };
        look();
    }

    // Tells once nobody has touched anything for `quiet` milliseconds, and when somebody does.
    _watchIdle(quiet) {
        const monitor = global.backend.get_core_idle_monitor();
        for (const id of this._idle ?? []) monitor.remove_watch(id);
        this._idle = [];
        if (!quiet) return;
        const idle = monitor.add_idle_watch(quiet, () => {
            this._call("Idle", true);
            this._idle[1] = monitor.add_user_active_watch(() => {
                this._idle.length = 1;
                this._call("Idle", false);
            });
        });
        this._idle = [idle];
    }

    // Shows the menu in the top bar, or takes it away.
    _show(menu) {
        if (!menu) {
            this._button?.destroy();
            this._button = null;
            return;
        }
        if (!this._button) {
            this._button = new PanelMenu.Button(0.5, "Mistle");
            this._icon = new St.Icon({
                gicon: Gio.icon_new_for_string(menu.icon),
                style_class: "system-status-icon",
            });
            this._button.add_child(this._icon);
            this._entries = "";
            Main.panel.addToStatusArea(BUS, this._button);
        }
        this._icon.opacity = menu.sleeping ? 115 : 255;
        const ids = entries => entries.map(e => [e.id, e.under && ids(e.under)]);
        const entries = JSON.stringify(ids(menu.entries));
        if (entries !== this._entries) {
            this._entries = entries;
            this._items = new Map();
            this._button.menu.removeAll();
            this._fill(this._button.menu, menu.entries);
        }
        this._say(menu.entries);
    }

    _fill(menu, entries) {
        for (const { id, text, under } of entries) {
            let item;
            if (under) {
                item = new PopupMenu.PopupSubMenuMenuItem(text);
                this._fill(item.menu, under);
            } else if (text === undefined) item = new PopupMenu.PopupSeparatorMenuItem();
            else {
                item = new PopupMenu.PopupMenuItem(text);
                item.connect("activate", () => this._call("Chosen", [id, this._token()]));
            }
            // There are more of them than GNOME expects of a menu.
            item.set_style("padding-top: 5px; padding-bottom: 5px;");
            this._items.set(id, item);
            menu.addMenuItem(item);
        }
    }

    // Brings what the entries say up to date.
    _say(entries) {
        const { CHECK, DOT, NONE } = PopupMenu.Ornament;
        for (const { id, text, enabled, mark, on, under } of entries) {
            const item = this._items.get(id);
            if (text === undefined) continue;
            item.label.text = text;
            if (under) {
                this._say(under);
                continue;
            }
            item.setSensitive(enabled);
            if (mark) item.setOrnament(on ? (mark === "check" ? CHECK : DOT) : NONE);
        }
    }

    // The leave to open a window.
    _token() {
        const context = global.create_app_launch_context(0, -1);
        const flags = Gio.AppInfoCreateFlags.NONE;
        const home = Gio.AppInfo.create_from_commandline("mistle-home", "Mistle", flags);
        return context.get_startup_notify_id(home, []) ?? "";
    }

    // Clears the desktop of everything but Mistle, until Esc.
    _hideAll({ windows }) {
        if (this._hidden) return;
        const all = [...this._watched.keys()].filter(w => !isOurs(w));
        const named = windows.map(id => all.find(w => String(w.get_id()) === id));
        const icons = all.filter(w => w.get_window_type() === Meta.WindowType.DESKTOP);
        const esc = global.display.grab_accelerator("Escape", Meta.KeyBindingFlags.NONE);
        const key = Meta.external_binding_name_for_action(esc);
        if (esc !== Meta.KeyBindingAction.NONE)
            Main.wm.allowKeybinding(key, Shell.ActionMode.NORMAL);
        const pressed = global.display.connect("accelerator-activated", (_, action) => {
            if (action === esc) this._call("Escaped", true);
        });
        this._hidden = { windows: named.filter(w => w), icons, shell: new Set(), esc, pressed };
        for (const w of this._hidden.windows) w.minimize();
        for (const w of icons) w.get_compositor_private()?.set_opacity(0);
        this._hideShell();
    }

    // The top bar and docks. GNOME shows them again with the overview.
    _hideShell() {
        if (!this._hidden) return;
        for (const { actor, trackFullscreen } of Main.layoutManager._trackedActors ?? []) {
            if (!trackFullscreen || !actor.visible) continue;
            this._hidden.shell.add(actor);
            actor.hide();
        }
    }

    _showAll({ front }) {
        if (!this._hidden) return;
        const { windows, icons, shell, esc, pressed } = this._hidden;
        this._hidden = null;
        global.display.disconnect(pressed);
        if (esc !== Meta.KeyBindingAction.NONE) {
            const key = Meta.external_binding_name_for_action(esc);
            Main.wm.allowKeybinding(key, Shell.ActionMode.NONE);
            global.display.ungrab_accelerator(esc);
        }
        for (const actor of shell) actor.show();
        Main.layoutManager._updateVisibility?.();
        const there = w => this._watched.has(w);
        for (const w of icons.filter(there)) w.get_compositor_private()?.set_opacity(255);
        for (const w of windows.filter(there)) w.unminimize();
        const first = windows.find(w => there(w) && String(w.get_id()) === front);
        first?.activate(global.display.get_current_time_roundtrip());
    }
}
