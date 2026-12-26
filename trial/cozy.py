"""The Cozy Box, the escape, the rub and the purr on a real desktop. Usage: cozy.py box|rub|purr|nap"""
from crawl import *
import glob
APP = "/Applications/Mistle.app"; OBJECTS = os.path.expanduser("~/Library/Application Support/Mistle/objects.json")
W, H = map(int, run("sound", "size").split())
def dock():
    r = subprocess.run(["osascript", "-e", 'tell application "System Events" to tell process "Dock" to get {position, size} of list 1'], capture_output=True, text=True)
    return [int(x) for x in re.findall(r"-?\d+", r.stdout)]
def film(name, seconds, fps=60):
    f = subprocess.Popen([f"{T}/sound", "film", str(seconds), f"{OUT}/{name}.mov", str(fps)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    line = f.stdout.readline().strip()
    if line != "filming": say("  !! film", name, line)
    f.t0 = time.time(); f.name = name; f.seconds = seconds; return f
def cut(f):
    rest = f.communicate(timeout=f.seconds + 240)[0].strip(); say("filmed", f.name, rest); print(run("sound", "levels", f"{OUT}/{f.name}.mov").rstrip(), flush=True)
def at(f, what): say(f"  film {f.name} +{time.time() - f.t0:.1f} s:", what)
def ears(seconds):
    return subprocess.Popen([f"{T}/sound", "watch", pid("Mistle"), str(seconds)], stdout=subprocess.PIPE, text=True)
def heard(e):
    out = e.communicate()[0].rstrip(); print(out, flush=True); return out
def scan(y, x0=4, x1=None):
    x1 = x1 or W - 4
    return [list(map(int, l.split())) for l in run("poke", "scan", pid("Mistle"), x0, y, x1, y, (x1 - x0) // 9).splitlines()]
def grounds():
    d = dock(); return ([d[1] - 6, d[1] - 2, d[1]] if d else []) + [H]
def where():
    """A place on the cat, found by the colour of the fur above the Dock and above the floor."""
    d = dock(); top = d[1] if d else H
    r = run("sound", "cat", top - 100, top).split()
    return (float(r[0]), float(r[1])) if len(r) == 3 else None
def look():
    """Where the box and the cat are: the middle of the box on its ground, and a place on the cat to take it by."""
    box = cat = None
    for g in grounds():
        for x, y, l, t, w, h, layer in scan(g - 16):
            if abs(w - 92) <= 3 and h <= 24: box = box or (l + w / 2, t + h + 8.5)
        if box: break
    run("poke", "move", W - 30, 200); cat = where(); say("  box", box, "cat", cat); return box, cat
def drag(x0, y0, x1, y1): run("poke", "drag", x0, y0, x1, y1)
def fresh():
    for o in ({"type": "set_wallpaper", "on": True}, {"type": "set_paused", "paused": False}, {"type": "set_cat_enabled", "enabled": True}, {"type": "remove_snowballs", "all": True}, {"type": "set_density", "name": "Light"}, {"type": "set_wind", "name": "Breeze"}, {"type": "set_fps", "fps": 60}): send(o)
def quit_app():
    send({"type": "quit"}); end = time.time() + 15
    while pid("Mistle") and time.time() < end: time.sleep(.2)
def open_app(wait=12):
    subprocess.run(["open", "-g", APP]); time.sleep(wait); subprocess.run(["pkill", "-x", "Home"])
def put_in():
    """Takes the cat to the box by hand."""
    box, cat = look()
    if not box or not cat: fail("no box or no cat to put into it"); return None
    drag(*cat, box[0], box[1] - 78); run("poke", "move", W - 30, 200); return box
def click(x, y): run("poke", "move", x, y); time.sleep(.4); run("poke", "click", x, y); run("poke", "move", W - 30, 200)

def trial_switches():
    subprocess.run(["open", f"{APP}/Contents/Helpers/Home.app"]); time.sleep(6)
    skip = find("Home", "Skip Tour", wait=1)
    if skip: crawl_click(skip); time.sleep(1.5)
    tab = find("Home", "Objects", wait=5)
    if not tab: return fail("no Objects tab")
    crawl_click(tab); time.sleep(1.5)
    for label, key in (("Cozy Box", "cozy_box"), ("Kiri's Purr", "cat_purr")):
        role = next((r for r, l, n, e in controls() if l == label), None)
        if not role: fail(label, "is not in the settings"); continue
        e = reach(role, label, 0); shot(f"home-{key}-off"); crawl_click(e); time.sleep(1.2)
        say(label, "->", state().get(key)); state().get(key) is True or fail(label, "does not turn on"); shot(f"home-{key}-on")
    subprocess.run(["pkill", "-x", "Home"])

def trial_box():
    fresh(); trial_switches(); time.sleep(12); shot("desk"); say("dock", dock(), "screen", W, H)
    box, cat = look()
    if not box: return fail("no box on the desktop")
    say("-- put in by hand, and petted there"); f = film("1-by-hand", 44); e = ears(40)
    at(f, "take the cat"); put_in(); at(f, "let go"); time.sleep(9)
    b, c = look(); at(f, "pet the cat in the box"); click(box[0] + 6, box[1] - 52); time.sleep(1.5); click(box[0] + 6, box[1] - 52); at(f, "petted twice"); heard(e); cut(f)
    say("-- the snowplow comes"); f = film("2-escape", 26); at(f, "plow"); send({"type": "run_snowplow"}); cut(f); shot("after-plow")
    say("-- the box is dragged with the cat in it"); time.sleep(4); f = film("3-drag", 40); box = put_in(); time.sleep(6)
    if box:
        to = box[0] - 220 if box[0] > W / 2 else box[0] + 220
        at(f, "drag the box"); drag(box[0] - 25, box[1] - 17, to, box[1] - 120); time.sleep(4); b, c = look(); at(f, "take the cat out")
        drag(to + 6, box[1] - 45, to + (130 if to < W / 2 else -130), box[1] - 70); run("poke", "move", W - 30, 200)
    cut(f)
    say("-- petted in the open"); time.sleep(5); b, c = look(); f = film("4-pet", 22); e = ears(20)
    if c: click(*c); at(f, "one stroke"); time.sleep(3); click(*c); at(f, "another")
    heard(e); cut(f)
    say("-- a call"); print(run("sound", "devices"), flush=True); mic = subprocess.Popen([f"{T}/sound", "listen", "12"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True); time.sleep(3)
    print(run("sound", "devices"), flush=True); b, c = look(); e = ears(8)
    if c: click(*c)
    out = heard(e); "plays" in out and fail("the cat purrs during a call"); say(mic.communicate()[0].rstrip())
    time.sleep(3); b, c = look(); e = ears(9)
    if c: click(*c)
    out = heard(e); "plays" in out or fail("no purr after the call")
    say("-- paused in the middle"); time.sleep(4); b, c = look(); e = ears(9)
    if c: click(*c)
    time.sleep(2.5); send({"type": "set_paused", "paused": True}); say("  paused"); heard(e); send({"type": "set_paused", "paused": False}); time.sleep(3)
    say("-- quit and open again"); before = look()[0]; quit_app(); say("saved", json.load(open(OBJECTS)).get("cozy_box_x")); open_app(16); after = look()[0]
    say("box before", before, "after", after); before and after and abs(before[0] - after[0]) > 2 and fail("the box came back elsewhere"); shot("again")

def pet(what):
    c = where(); say(what, c)
    if not c: fail("no cat to pet:", what); return None
    click(*c); return c
def trial_purr():
    fresh()
    for o in ({"type": "set_cozy_box", "on": False}, {"type": "set_cat_purr", "on": True}, {"type": "set_hesper_auto", "enabled": False}, {"type": "set_snowplow_auto", "on": False}): send(o)
    time.sleep(16); shot("purr-desk")
    say("-- sitting without a stroke"); e = ears(14); "plays" in heard(e) and fail("heard without a stroke")
    say("-- one stroke, and then nothing"); f = film("7-stroke", 18); e = ears(17); time.sleep(1.5); at(f, "stroke"); pet("  cat"); "plays" in heard(e) or fail("no purr after a stroke"); cut(f)
    say("-- three strokes"); time.sleep(3); f = film("8-strokes", 26); e = ears(25); time.sleep(1); c = pet("  cat"); at(f, "stroke"); time.sleep(1.6); c and click(*c); at(f, "stroke"); time.sleep(1.6); c and click(*c); at(f, "stroke"); heard(e); cut(f)
    say("-- Hesper"); time.sleep(3); f = film("9-hesper", 75); e = ears(74); send({"type": "invite_hesper"}); heard(e); cut(f)
    say("-- the snowplow in the middle of a purr"); time.sleep(3); f = film("10-plow", 26); e = ears(25); time.sleep(1); pet("  cat"); time.sleep(2.2); at(f, "plow"); send({"type": "run_snowplow"}); heard(e); cut(f)
    say("-- switched off in the middle"); time.sleep(4); e = ears(9); pet("  cat"); time.sleep(2); send({"type": "set_cat_purr", "on": False}); say("  off"); heard(e); time.sleep(2)
    e = ears(6); pet("  cat"); "plays" in heard(e) and fail("heard with the switch off"); send({"type": "set_cat_purr", "on": True})

def trial_rub():
    fresh(); send({"type": "make_snowball"}); time.sleep(3); quit_app(); o = json.load(open(OBJECTS)); say("objects", o)
    key = next(iter(o["screens"])); d = dock(); x = d[0] + d[2] * .62 if d else W * .62
    o["screens"][key] = [{"x": x, "radii": [26., 18., 12.]}]; json.dump(o, open(OBJECTS, "w")); open_app(6); say("snowman", state().get("snowballs"))
    f = film("5-rub", 420, 30); cut(f)

def trial_nap():
    fresh(); send({"type": "set_cozy_box", "on": True}); send({"type": "set_cat_purr", "on": True}); time.sleep(10); look()
    e = ears(1680); f = film("6-nap", 1680, 15); cut(f); heard(e)

def trial_hover():
    fresh()
    for o in ({"type": "set_cozy_box", "on": False}, {"type": "set_hesper_auto", "enabled": False}, {"type": "set_snowplow_auto", "on": False}): send(o)
    time.sleep(8)
    for way in ("plain", "filmed", "plain", "filmed", "sampled"):
        quit_app(); open_app(18); c = where(); say("--", way, "cat", c); shot(f"hover-{way}")
        if not c: fail("no cat"); continue
        f = film(f"hover-{way}", 22) if way == "filmed" else None; time.sleep(1.5)
        s = subprocess.Popen(["sample", pid("Mistle"), "4", "1", "-mayDie", "-file", f"{OUT}/sample.log"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) if way == "sampled" else None
        if s: time.sleep(1)
        print(run("poke", "latency", pid("Mistle"), c[0], c[1], 5).rstrip(), flush=True)
        if s: s.wait(timeout=60)
        if f: cut(f)

crawl_click = lambda e: run("poke", "click", e["x"], e["y"])
os.makedirs(OUT, exist_ok=True)
{"box": trial_box, "rub": trial_rub, "purr": trial_purr, "nap": trial_nap, "hover": trial_hover}[sys.argv[1]]()
say("app", "runs" if pid("Mistle") else "GONE"); pid("Mistle") or fail("Mistle is gone")
print("FAULTS:", *(bad or ["none"]), sep="\n  ")
for r in glob.glob(os.path.expanduser("~/Library/Logs/DiagnosticReports/Mistle*")): print("crash report", r)
