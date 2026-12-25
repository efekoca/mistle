// Runs inside KWin and tells Mistle where the pointer goes, at most 60 times a second and never
// while it rests. Wayland tells a client only about a pointer over its own surfaces, and Mistle's
// take none. Loaded only while snow shows.

const timer = new QTimer();
timer.interval = 16;
timer.singleShot = true;
let moved = false;

function tell() {
    moved = false;
    timer.start();
    const at = workspace.cursorPos;
    callDBus(
        "app.getmistle.mistle",
        "/app/getmistle/mistle/Windows",
        "app.getmistle.mistle.Windows",
        "Pointer",
        JSON.stringify([at.x, at.y]),
    );
}

timer.timeout.connect(() => {
    if (moved) tell();
});
workspace.cursorPosChanged.connect(() => {
    if (timer.active) moved = true;
    else tell();
});
tell();
