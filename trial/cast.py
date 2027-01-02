#!/usr/bin/env python3
"""cast.py <file> <seconds>: a video of the screen by GNOME itself, which stops when the asker leaves the bus."""
import sys, time
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
D, P = "org.gnome.Shell.Screencast", "/org/gnome/Shell/Screencast"
def call(method, args=None): return bus.call_sync(D, P, D, method, args, None, 0, 20000, None).unpack()
print(call("Screencast", GLib.Variant("(sa{sv})", (sys.argv[1], {"framerate": GLib.Variant("i", 30), "draw-cursor": GLib.Variant("b", True)}))))
time.sleep(float(sys.argv[2])); print(call("StopScreencast"))
