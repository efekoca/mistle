"""Presses every control with real clicks and prints what each one changed. Usage: crawl.py menu|home"""
import json, os, re, socket, subprocess, sys, time
T, OUT = "/tmp/disp", os.path.join(os.getcwd(), "out")
SOCK = os.path.expanduser("~/Library/Application Support/Mistle/agent.sock")
bad = []

def run(tool, *a):
    return subprocess.run([f"{T}/{tool}", *map(str, a)], capture_output=True, text=True).stdout
def pid(name):
    r = subprocess.run(["pgrep", "-x", name], capture_output=True, text=True).stdout.split()
    return r[0] if r else None
def say(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)
def fail(*a):
    bad.append(" ".join(map(str, a))); say("  !!", *a)
def shot(name):
    subprocess.run(["screencapture", "-x", "-m", f"{OUT}/{name}.png"])

def state():
    s = socket.socket(socket.AF_UNIX); s.settimeout(4); buf = b""
    try:
        s.connect(SOCK); s.sendall(b'{"type":"refresh"}\n')
        while True:
            more = s.recv(65536)
            if not more: return {}
            buf += more
            for line in buf.split(b"\n")[:-1]:
                o = json.loads(line)
                if o.get("type") == "state": return o
            buf = buf.split(b"\n")[-1]
    except (TimeoutError, ConnectionRefusedError, FileNotFoundError): # busy, or it has quit
        return {}
    finally: s.close()
def send(o):
    s = socket.socket(socket.AF_UNIX); s.connect(SOCK); s.sendall((json.dumps(o) + "\n").encode()); time.sleep(.4); s.close()
def flat(o, at=""):
    if isinstance(o, dict): return {k: v for n in o for k, v in flat(o[n], f"{at}.{n}" if at else n).items()}
    if isinstance(o, list) and o and isinstance(o[0], dict): return {k: v for n, x in enumerate(o) for k, v in flat(x, f"{at}[{n}]").items()}
    return {at: json.dumps(o)}
QUIET = re.compile(r"^(updates\.last|memory|recipe|crash)")
def diff(a, b):
    a, b = flat(a), flat(b)
    return {k: f"{a.get(k)} -> {b.get(k)}" for k in sorted(a.keys() | b.keys()) if a.get(k) != b.get(k) and not QUIET.match(k)}

def tree(app):
    p = pid(app)
    return [json.loads(l) for l in run("ui", p, "json").splitlines()] if p else []
def name(e): return e["title"] or e["desc"] or e["titled"] or e["hint"] or (e["value"] if e["role"] == "AXStaticText" else "") or e["help"]
def find(app, label, role=None, wait=3.0):
    end = time.time() + wait
    while True:
        for e in tree(app):
            if name(e) == label and (role is None or e["role"] == role): return e
        if time.time() > end: return None
        time.sleep(.2)
def click(e): run("poke", "click", e["x"], e["y"])

# --- the menu ---
def menu_open(): return subprocess.run([f"{T}/poke", "open", pid("Mistle") or "0"]).returncode == 0
def menu():
    for _ in range(3):
        if menu_open(): return True
        run("poke", "click", *run("poke", "icon", pid("Mistle")).split()); time.sleep(.8)
    fail("the menu does not open"); return False
def press(label, want=None, wait=1.0, quiet=False):
    """Clicks a control of the menu; `want` is a dict of dotted keys and values, or a function of the state."""
    before = state()
    if not menu(): return
    e = find("Mistle", label, wait=1)
    if not e: return fail(f"{label}: not in the menu")
    if not e["on"]: return fail(f"{label}: dimmed")
    click(e); end = time.time() + wait + 3
    while True:
        time.sleep(.3); now = state(); f = flat(now)
        ok = want is None or (want(now) if callable(want) else all(f.get(k) == json.dumps(v) for k, v in want.items()))
        if ok or time.time() > end: break
    d = diff(before, now)
    if not quiet: say(f"menu: {label}:", d or "nothing changed", "" if menu_open() else "(menu closed)")
    if not ok: fail(f"{label}: wanted {want if not callable(want) else 'something else'}, got {d}")

def trial_menu():
    s = state(); say("start:", {k: s[k] for k in ("density", "wind", "snowfall", "paused", "status")})
    for d in s["densities"]: press(d, {"density": d})
    for w in s["winds"]: press(w, {"wind": w})
    press("Snowfall", {"snowfall": False}); shot("menu-1-no-snowfall"); press("Snowfall", {"snowfall": True})
    press("Automatic", {"automatic_weather": True}); shot("menu-2-automatic"); press("Moderate", {"automatic_weather": False, "density": "Moderate"})
    press("Christmas Tree", {"tree.enabled": True}); time.sleep(2); shot("menu-3-tree"); press("Christmas Tree", {"tree.enabled": False}); press("Christmas Tree", {"tree.enabled": True})
    loose = lambda n: lambda s: s["snowballs"]["loose"] == n
    press("Make a Snowball", loose(1)); press("Make a Snowball", loose(2)); time.sleep(1); shot("menu-4-snowballs")
    press("Remove Snowballs…"); time.sleep(.6); shot("menu-5-remove"); b = find("Mistle", "Cancel", "AXButton")
    if b: click(b); time.sleep(.6); loose(2)(state()) or fail("Cancel removed snowballs")
    else: fail("no question before removing")
    press("Remove Snowballs…"); time.sleep(.6); b = find("Mistle", "Remove from This Screen", "AXButton")
    if b: click(b); time.sleep(1); loose(0)(state()) or fail("snowballs still there", state()["snowballs"])
    menu(); time.sleep(.3); shot("menu-6-undo"); say("  tiles now:", [name(e) for e in tree("Mistle") if "Snowball" in name(e)])
    undo = next((name(e) for e in tree("Mistle") if name(e).startswith("Undo")), None)
    press(undo, loose(2)) if undo else fail("no undo in the menu")
    press("Run Snowplow", {"snowplow_running": True}); time.sleep(3); shot("menu-7-plow")
    end = time.time() + 40
    while state().get("snowplow_running") and time.time() < end: time.sleep(1)
    say("  after the plow:", state()["snowballs"], state()["status"]); shot("menu-8-after-plow")
    press("Invite Hesper", {"hesper_running": True}); time.sleep(5); shot("menu-9-hesper"); send({"type": "end_hesper_visit"})
    press("Pause Effects", {"paused": True}); time.sleep(1); menu(); time.sleep(.4); shot("menu-10-paused"); press("Resume Effects", {"paused": False})
    for b in ("10 Minutes", "30 Minutes", "1 Hour"):
        press(b, lambda s: s["status"] != "Snowing"); say("  status:", state()["status"]); menu(); time.sleep(.4); shot(f"menu-11-{b[:2]}"); press("End Break", {"paused": False})
    say("-- keys"); ESC = 53
    menu(); run("poke", "key", ESC); time.sleep(.5); menu_open() and fail("Esc does not close the menu")
    menu(); run("poke", "key", 35, "cmd"); time.sleep(.8); state()["paused"] or fail("⌘P does not pause"); say("  menu after ⌘P:", "open" if menu_open() else "closed")
    menu(); run("poke", "key", 35, "cmd"); time.sleep(.8); state()["paused"] and fail("⌘P does not resume")
    menu_open() and (run("poke", "key", ESC), time.sleep(.4))
    menu(); before = state()
    for k in (48, 48, 48): run("poke", "key", k); time.sleep(.2)
    shot("menu-12-tab"); run("poke", "key", 49); time.sleep(.8); say("  three tabs and space:", diff(before, state())); menu_open() and (run("poke", "key", ESC), time.sleep(.4))
    menu(); before = state()
    for k in (125, 125, 125, 125): run("poke", "key", k); time.sleep(.2)
    shot("menu-13-arrows"); run("poke", "key", 36); time.sleep(.8); say("  four downs and return:", diff(before, state())); menu_open() and (run("poke", "key", ESC), time.sleep(.4))
    send({"type": "end_break"}); send({"type": "set_paused", "paused": False})
    menu(); run("poke", "key", 43, "cmd"); time.sleep(4); say("  ⌘,:", "Home runs" if pid("Home") else "no Home"); pid("Home") or fail("⌘, does not open the settings"); subprocess.run(["pkill", "-x", "Home"]); time.sleep(1)
    press("Settings…"); time.sleep(4); pid("Home") or fail("Settings… does not open the settings"); shot("menu-14-settings")
    press("Quit"); time.sleep(3); pid("Mistle") and fail("Quit does not quit")

# --- the settings window ---
HOLD = {"Quit", "Install Update…", "Skip Tour", "Show Report"}
CONTROLS = {"AXButton", "AXCheckBox", "AXRadioButton", "AXSlider", "AXPopUpButton", "AXTextField", "AXSwitch", "AXIncrementor", "AXMenuButton"}
TABS = ("Snow", "Objects", "Wallpaper", "General")
def controls():
    seen, out = {}, []
    for e in tree("Home"):
        if e["role"] in CONTROLS and not re.search("CloseButton|MinimizeButton|FullScreenButton|ZoomButton|Page|Arrow", e["sub"]):
            key = (e["role"], name(e)); n = seen[key] = seen.get(key, -1) + 1; out.append((*key, n, e))
    return out
def again(role, label, n):
    return next((e for r, l, m, e in controls() if (r, l, m) == (role, label, n)), None)
def window(): return next((e for e in tree("Home") if e["role"] == "AXWindow"), None)
def reach(role, label, n):
    """The element, scrolled into the window."""
    for _ in range(14):
        e, w = again(role, label, n), window()
        if not e or not w: return None
        top, bottom = w["y"] - w["h"] / 2 + 104, w["y"] + w["h"] / 2 - 10
        if sheets() or label in TABS or top < e["y"] - e["h"] / 2 and e["y"] + e["h"] / 2 < bottom: return e
        run("poke", "wheel", w["x"], w["y"] + 60, int(max(-500, min(500, e["y"] - w["y"] - 40)))); time.sleep(.45)
    say("     stuck:", label, {k: e[k] for k in "xywh"}, "window", {k: w[k] for k in "xywh"}); return None
def describe(e): return f'{e["role"][2:]} "{name(e)}"' + (f' = {e["value"]}' if e["value"] else "") + ("" if e["on"] else " (dimmed)")
def sheets(): return [e for e in tree("Home") if e["role"] in ("AXSheet", "AXPopover", "AXMenu") or e["sub"] in ("AXDialog", "AXSystemDialog")]

def work(tab, role, label, n):
    e = reach(role, label, n)
    if not e: return fail(f"{tab}: {role} {label}: out of reach")
    if not e["on"]: return say("  dimmed:", describe(e))
    if label in HOLD: return say("  left alone:", describe(e))
    before, windows, was = state(), len(sheets()), e["value"]
    if role == "AXTextField":
        words = {"Cat Name": "Pamuk", "Name": "Pamuk"}.get(label, before.get("recipe") or "x")
        click(e); time.sleep(.3); run("poke", "key", 0, "cmd"); run("poke", "type", words); time.sleep(.3); run("poke", "key", 36); time.sleep(1); now = state()
        say(f"  {describe(e)}: typed {words}:", diff(before, now) or "no state change")
        if now.get("previewing"): shot("home-recipe"); say("     preview:", [describe(c[3]) for c in controls() if c[1] in ("Cancel", "Apply", "Try")]); send({"type": "end_preview"})
        return
    if role == "AXSlider":
        x0, x1 = e["x"] - e["w"] / 2, e["x"] + e["w"] / 2
        run("poke", "drag", x0 + e["w"] * .5, e["y"], x0 + e["w"] * .8, e["y"])
    else: click(e)
    time.sleep(.9); now, d = state(), None
    d = diff(before, now); after = again(role, label, n)
    note = f'{was} -> {after["value"]}' if after and after["value"] != was else ""
    opened = len(sheets()) > windows
    say(f"  {describe(e)}:", d or "no state change", note, "OPENED" if opened else "")
    if opened:
        shot(f"home-{tab}-{re.sub('[^A-Za-z]', '', label)}"); say("     inside:", [describe(c[3]) for c in controls()][-14:])
        run("poke", "key", 53); time.sleep(.7)
        if len(sheets()) > windows:
            for l in ("Cancel", "Close", "Done"):
                b = again("AXButton", l, 0)
                if b: click(b); time.sleep(.7); break
            len(sheets()) > windows and fail(f"{tab}: {label}: Esc and Cancel leave it open")
    elif not d and not note: bad.append(f"{tab}: {describe(e)} changed nothing")
    if now.get("paused") and not before.get("paused"): send({"type": "end_break"}); send({"type": "set_paused", "paused": False}); time.sleep(.6)
    if label == "Check Now":
        time.sleep(3); shot("home-update"); say("     agent windows:", [name(e) for e in tree("Mistle") if e["role"] in ("AXWindow", "AXStaticText", "AXButton")][-8:]); run("poke", "key", 36); time.sleep(1); state() or fail("the update box is still open")
    if role == "AXCheckBox":
        e = reach(role, label, n)
        if e and e["on"]:
            click(e); time.sleep(.8); back = diff(before, state())
            if back: say("     and back:", back)

def trial_home():
    if not pid("Home"): press("Settings…"); time.sleep(4)
    w = window(); say("window:", w and (w["title"], w["w"], w["h"]))
    shot("home-0"); say("first page:", [name(e) for e in tree("Home") if e["role"] == "AXStaticText"][:30])
    for step in range(8): # the tour
        b = [e for r, l, n, e in controls() if l in ("Continue", "Done")]
        if not b: break
        say(f"tour {step}:", [describe(c[3]) for c in controls()]); extra = [e for r, l, n, e in controls() if l.startswith("Show ")]
        if extra: click(extra[0]); time.sleep(.8); say("   ", name(extra[0]), diff({}, state()).get("cat_enabled"))
        shot(f"home-tour-{step}"); click(next(e for e in b if name(e) in ("Continue", "Done"))); time.sleep(.9)
    for tab in sys.argv[2:] or TABS:
        e = next((e for r, l, n, e in controls() if l == tab), None)
        if not e: fail("no tab", tab); continue
        click(e); time.sleep(1.2); shot(f"home-{tab}"); found = [(r, l, n) for r, l, n, e in controls() if l not in TABS]
        say(f"== {tab}: {len(found)} controls")
        for r, l, n in found: work(tab, r, l, n)
        shot(f"home-{tab}-after")

# --- things on the desktop, with the mouse ---
def saved():
    try: return json.load(open(os.path.expanduser("~/Library/Application Support/Mistle/objects.json")))
    except FileNotFoundError: return {}
def scan(*a): return [tuple(map(int, l.split())) for l in run("poke", "scan", pid("Mistle"), *a).splitlines()]
def drag(a, b): run("poke", "drag", *a, *b)
def places(): s = saved(); return {k: ([[round(b["x"]), [round(r) for r in b["radii"]]] for b in v]) for k, v in s.get("screens", {}).items()}, {k: round(v) for k, v in s.get("tree_x", {}).items()}
def trial_objects():
    W, H = 1920, 1080
    send({"type": "set_cat_enabled", "enabled": False}); run("poke", "move", 700, 300); time.sleep(.4); send({"type": "make_snowball"}); time.sleep(4); say("one ball:", state()["snowballs"], places()); shot("objects-1-ball")
    at = scan(700, 890, 700, 1076, 32); say("under the pointer at x 700:", at)
    if not at: at = scan(560, H - 14, 860, H - 14, 60) or scan(560, H - 86, 860, H - 86, 60); say("along the ground:", at)
    if not at: return fail("no ball under the pointer")
    x, y, l, t, w, h, _ = at[-1]; ball = (l + w // 2, t + h // 2)
    drag(ball, (240, H - 150)); time.sleep(3); say("dragged to the left:", state()["snowballs"], places()); shot("objects-2-dragged")
    loc = [b for v in places()[0].values() for b in v]; loc and abs(loc[0][0] - 240) < 120 or fail("the ball is not near 240:", loc)
    at = scan(100, H - 12, 420, H - 12, 64); say("there:", at)
    if at:
        x, y, l, t, w, h, _ = at[-1]; drag((l + w // 2, t + h // 2), (300, 90)); time.sleep(4); say("dropped from high up:", state()["snowballs"]); shot("objects-3-dropped"); state()["snowballs"]["loose"] and fail("it did not break")
    press("Christmas Tree", {"tree.enabled": True}); run("poke", "key", 53); time.sleep(2); tree0 = places()[1]
    at = scan(20, H - 60, 900, H - 60, 110); say("trees:", at, tree0); shot("objects-4-tree")
    if at:
        x, y, l, t, w, h, _ = at[0]; drag((x + 6, y), (x + 306, y - 200)); time.sleep(2.5); say("tree dragged:", tree0, "->", places()[1]); shot("objects-5-tree"); places()[1] != tree0 or fail("the tree did not move")
    else: fail("no tree under the pointer")
    send({"type": "set_cat_enabled", "enabled": True}); time.sleep(14); shot("objects-6-cat"); trees = [a[2:6] for a in at]
    cats = []
    for y in (H - 24, H - 96): cats += [c for c in scan(4, y, W - 4, y, 190) if c[4] < 260 and c[2:6] not in trees]
    say("others under the pointer:", cats)
    if cats:
        x, y, l, t, w, h, _ = cats[-1]; c = scan(l, y, l + w, y, 12) or [cats[-1]]; x, y, l, t, w, h, _ = c[-1]
        drag((l + w // 2, t + h // 2), (500, 200)); shot("objects-7-carried"); time.sleep(3); shot("objects-8-cat-down"); say("cat carried from", (l, t, w, h))
    else: fail("no cat under the pointer")
    say("Mistle", pid("Mistle"), state()["status"])

def done(): say("DONE,", len(bad), "to look at"); [print("  -", b) for b in bad]
if __name__ == "__main__": {"menu": trial_menu, "home": trial_home, "objects": trial_objects}[sys.argv[1]](); done()
