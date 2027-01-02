#!/usr/bin/env python3
"""Sends lines to the agent's socket and prints what it says next, in short."""
import json, os, socket, sys

s = socket.socket(socket.AF_UNIX)
s.settimeout(5)
s.connect(sys.argv[1])
lines = s.makefile()
first = json.loads(lines.readline())
for command in sys.argv[2:] or ['{"type":"refresh"}']:
    s.sendall(command.encode() + b"\n")
    line = lines.readline()
    if not line:
        print(command, "->", "closed")
        break
    m = json.loads(line)
    if m["type"] == "error":
        print(command, "->", m)
        continue
    if os.environ.get("KEEP"):
        print(command, "->", {k: m.get(k) for k in os.environ["KEEP"].split(",")})
        continue
    keep = ("density", "wind", "fps", "paused", "status", "power_saving", "snowballs", "undo_snowballs",
            "snowplow_running", "snowplow_available", "cat_enabled", "hesper_running", "hesper_available")
    print(command, "->", {k: m.get(k) for k in keep}, "tree", (m.get("tree") or {}).get("enabled"),
          [(x["key"], x["name"], x["on"], x.get("paused_reason")) for x in m["screens"]])
