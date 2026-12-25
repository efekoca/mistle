// Runs inside KWin and tells Mistle where every window is. Wayland gives no client the frames of
// other windows, so this is the only way to see them without the user installing anything.

const service = "app.getmistle.mistle";
const path = "/app/getmistle/mistle/Windows";
const iface = "app.getmistle.mistle.Windows";

function kind(w) {
    if (w.desktopWindow) return "desktop";
    if (w.dock) return "dock";
    // Layer-shell surfaces (overlays, OSDs) report as normal windows; these give them away.
    if (!w.moveable && !w.resizeable && w.skipTaskbar) return "other";
    if (w.normalWindow || w.dialog) return w.keepAbove ? "above" : "app";
    return "other";
}

function here(w) {
    const desktop = w.onAllDesktops || w.desktops.some(d => d.id === workspace.currentDesktop.id);
    const activity = w.activities.length === 0 || w.activities.indexOf(workspace.currentActivity) >= 0;
    return desktop && activity;
}

function describe(w) {
    const g = w.frameGeometry;
    return {
        id: String(w.internalId),
        pid: w.pid,
        kind: kind(w),
        class: String(w.resourceClass),
        x: g.x,
        y: g.y,
        w: g.width,
        h: g.height,
        fullscreen: w.fullScreen,
        minimized: w.minimized,
        hidden: w.hidden === true,
        here: here(w),
        active: w.active,
        moving: w.move || w.resize,
    };
}

// How much of the screen's bottom a maximised window leaves free.
function reserved(s) {
    const a = workspace.clientArea(KWin.MaximizeArea, s, workspace.currentDesktop);
    return s.geometry.y + s.geometry.height - a.y - a.height;
}

function send(method, value) {
    value.t = Date.now();
    callDBus(service, path, iface, method, JSON.stringify(value));
}

// `gone` is still in the stacking order while `windowRemoved` runs.
function all(gone) {
    send("Windows", {
        screens: workspace.screens.map(s => ({
            name: s.name,
            x: s.geometry.x,
            y: s.geometry.y,
            w: s.geometry.width,
            h: s.geometry.height,
            reserved: reserved(s),
        })),
        windows: workspace.stackingOrder
            .filter(w => !gone || String(w.internalId) !== String(gone.internalId))
            .map(describe),
    });
}

function watch(w) {
    w.frameGeometryChanged.connect(() => send("Frame", describe(w)));
    w.interactiveMoveResizeStarted.connect(() => all());
    w.interactiveMoveResizeFinished.connect(() => all());
    w.fullScreenChanged.connect(() => all());
    w.minimizedChanged.connect(() => all());
    if (w.hiddenChanged) w.hiddenChanged.connect(() => all());
    w.desktopsChanged.connect(() => all());
    w.activitiesChanged.connect(() => all());
    // Activation comes before the raise, so the list sent then still has the old order.
    if (w.stackingOrderChanged) w.stackingOrderChanged.connect(() => all());
}

workspace.windowList().forEach(watch);
workspace.windowAdded.connect(w => {
    watch(w);
    all();
});
workspace.windowRemoved.connect(w => all(w));
workspace.windowActivated.connect(() => all());
workspace.currentDesktopChanged.connect(() => all());
workspace.currentActivityChanged.connect(() => all());
workspace.screensChanged.connect(() => all());
if (workspace.stackingOrderChanged) workspace.stackingOrderChanged.connect(() => all());
all();
