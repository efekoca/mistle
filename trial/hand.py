#!/usr/bin/env python3
"""One pointer for the whole session: reads "click x y", "drag x y x y [seconds]", "glide x y, then x y seconds for each place on the way" (soft ends, no button; "carry" with it) and "move x y", "key keysym" and "press" / "lift" from standard input. Through Mutter's own input."""
import sys, time
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
D, P = "org.gnome.Mutter.RemoteDesktop", "/org/gnome/Mutter/RemoteDesktop"
def call(path, face, method, args=None): return bus.call_sync(D, path, face, method, args, None, 0, 5000, None)
session = call(P, D, "CreateSession").unpack()[0]
S = D + ".Session"
call(session, S, "Start")
def by(dx, dy): call(session, S, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (dx, dy)))
def button(on): call(session, S, "NotifyPointerButton", GLib.Variant("(ib)", (0x110, on)))
at = [0.0, 0.0]
def to(x, y): by(x - at[0], y - at[1]); at[:] = [x, y]
for _ in range(3): by(-4000, -4000); time.sleep(0.02)
for line in sys.stdin:
    what, *a = line.split(); a = [float(n) for n in a]
    if what == "key":
        for on in (True, False): call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (int(a[0]), on))); time.sleep(0.05)
        continue
    to(a[0], a[1]); time.sleep(0.12)
    if what == "click": button(True); time.sleep(0.06); button(False)
    if what == "drag":
        seconds = a[4] if len(a) > 4 else 1.0; steps = max(int(seconds * 60), 1); x, y = a[0], a[1]
        button(True); time.sleep(0.1)
        for i in range(1, steps + 1): to(x + (a[2] - x) * i / steps, y + (a[3] - y) * i / steps); time.sleep(seconds / steps)
        time.sleep(0.05); button(False)
    if what in ("glide", "carry"):
        if what == "carry": button(True); time.sleep(0.15)
        for i in range(2, len(a), 3):
            x, y = at; begin = time.time(); k = 0
            while k < 1: time.sleep(0.008); k = min((time.time() - begin) / a[i + 2], 1); e = k * k * (3 - 2 * k); to(x + (a[i] - x) * e, y + (a[i + 1] - y) * e)
        if what == "carry": time.sleep(0.25); button(False)
