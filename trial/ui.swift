// ui <pid> json                 every element of the app's windows, one JSON object each
// ui <pid> do <number> <action> performs an accessibility action on one of them
import AppKit
let pid = pid_t(CommandLine.arguments[1])!, app = AXUIElementCreateApplication(pid)
func get(_ e: AXUIElement, _ k: String) -> CFTypeRef? { var v: CFTypeRef?; AXUIElementCopyAttributeValue(e, k as CFString, &v); return v }
func text(_ e: AXUIElement, _ k: String) -> String { get(e, k).map { "\($0)" } ?? "" }
func frame(_ e: AXUIElement) -> CGRect {
    var p = CGPoint.zero, z = CGSize.zero
    if let v = get(e, "AXPosition") { AXValueGetValue(v as! AXValue, .cgPoint, &p) }
    if let v = get(e, "AXSize") { AXValueGetValue(v as! AXValue, .cgSize, &z) }
    return CGRect(origin: p, size: z)
}
var all: [(AXUIElement, Int, Int)] = []
func walk(_ e: AXUIElement, _ depth: Int, _ window: Int) {
    all.append((e, depth, window))
    for k in get(e, "AXChildren") as? [AXUIElement] ?? [] { walk(k, depth + 1, window) }
}
for (n, w) in (get(app, "AXWindows") as? [AXUIElement] ?? []).enumerated() { walk(w, 0, n) }
if CommandLine.arguments[2] == "do" {
    print(AXUIElementPerformAction(all[Int(CommandLine.arguments[3])!].0, CommandLine.arguments[4] as CFString).rawValue)
} else {
    for (i, (e, depth, window)) in all.enumerated() {
        let role = text(e, "AXRole")
        if ["AXGroup", "AXScrollArea", "AXImage", "AXUnknown"].contains(role) { continue }
        var titled = ""
        if let t = get(e, "AXTitleUIElement") { let t = t as! AXUIElement; titled = text(t, "AXValue") + text(t, "AXTitle") }
        let f = frame(e); var acts: CFArray?; AXUIElementCopyActionNames(e, &acts)
        let o: [String: Any] = ["i": i, "depth": depth, "win": window, "role": role, "titled": titled, "hint": text(e, "AXPlaceholderValue"), "sub": text(e, "AXSubrole"), "title": text(e, "AXTitle"), "desc": text(e, "AXDescription"),
            "value": text(e, "AXValue"), "help": text(e, "AXHelp"), "on": text(e, "AXEnabled") != "0", "x": f.midX, "y": f.midY, "w": f.width, "h": f.height, "acts": (acts as? [String]) ?? []]
        print(String(data: try! JSONSerialization.data(withJSONObject: o, options: .sortedKeys), encoding: .utf8)!)
    }
}
