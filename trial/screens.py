#!/usr/bin/env python3
"""screens.py <scale of the first screen> [<scale of the second>]: sets the scales, screens side by side."""
import sys
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
D, P = "org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig"
def call(method, args=None): return bus.call_sync(D, P, D, method, args, None, 0, 8000, None).unpack()
serial, monitors, logical, properties = call("GetCurrentState")
print("layout mode", properties.get("layout-mode"), [(l[0], l[1], l[2], l[5][0][0]) for l in logical])
x, new = 0, []
for (name, modes, _), scale in zip(monitors, [float(s) for s in sys.argv[1:]]):
    mode = next((m for m in modes if m[6].get("is-current")), modes[0])
    scale = min(mode[5], key=lambda s: abs(s - scale))  # GNOME takes only the ones it offers
    new.append((x, 0, scale, 0, x == 0, [(name[0], mode[0], {})]))
    x += round(mode[1] / scale) if properties.get("layout-mode") == 1 else mode[1]
call("ApplyMonitorsConfig", GLib.Variant("(uua(iiduba(ssa{sv}))a{sv})", (serial, 1, new, {})))
_, _, logical, _ = call("GetCurrentState"); print("now", [(l[0], l[1], l[2], l[5][0][0]) for l in logical])
