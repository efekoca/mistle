#!/usr/bin/env python3
"""Runs JavaScript in Home's page and prints what it gives; `click:<text>` clicks what says that and
`tall:<name>` saves a picture of the whole page, `high` pixels of it."""
import base64, json, sys, time, urllib.request
import websocket

for _ in range(40):
    try:
        tabs = json.load(urllib.request.urlopen("http://127.0.0.1:9222/json", timeout=2))
        page = next(t for t in tabs if t["type"] == "page")
        break
    except Exception:
        time.sleep(0.5)
else:
    sys.exit("no page")
ws = websocket.create_connection(page["webSocketDebuggerUrl"], suppress_origin=True)
CLICK = """(() => { const all = [...document.querySelectorAll('button,[role=tab],[role=switch],[role=radio],label,input')];
const says = (e) => [e.innerText, e.getAttribute('aria-label'), e.value].some((t) => (t || '').trim() === %s);
const e = all.find(says); if (!e) return 'nothing says that'; e.scrollIntoView({block: 'center'}); e.click(); return 'clicked'; })()"""
def call(method, **params):
    call.n = getattr(call, "n", 1000) + 1
    ws.send(json.dumps({"id": call.n, "method": method, "params": params}))
    while (m := json.loads(ws.recv())).get("id") != call.n:
        pass
    return m.get("result") or m

for n, code in enumerate(sys.argv[1:], 1):
    if code.startswith("tall:"):
        name, high = (code[5:].split(":") + ["2600"])[:2]
        call("Emulation.setDeviceMetricsOverride", width=520, height=int(high), deviceScaleFactor=1, mobile=False)
        time.sleep(1.2)
        r = call("Page.captureScreenshot", format="png")
        if "data" in r:
            open(f"/w/out/{name}.png", "wb").write(base64.b64decode(r["data"]))
        print(name, "saved" if "data" in r else r)
        call("Emulation.clearDeviceMetricsOverride")
        continue
    if code.startswith("click:"):
        text, code = code[6:], CLICK % json.dumps(code[6:])
        print(text, end=": ")
    ws.send(json.dumps({"id": n, "method": "Runtime.evaluate",
                        "params": {"expression": code, "awaitPromise": True, "returnByValue": True}}))
    while (m := json.loads(ws.recv())).get("id") != n:
        pass
    r = m.get("result", {})
    print(r.get("exceptionDetails", {}).get("exception", {}).get("description") or r.get("result", {}).get("value"))
    time.sleep(0.6)
