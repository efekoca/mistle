import AppKit
func post(_ e: CGEvent?) { e?.post(tap: .cghidEventTap) }
let a = CommandLine.arguments
let clock = DateFormatter(); clock.dateFormat = "HH:mm:ss.SSS"
/// Which display macOS takes as the active one, by its place in NSScreen.screens (a private call, for trials only).
let sky = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_NOW)
func activeDisplay() -> String {
    guard let c = dlsym(sky, "CGSMainConnectionID"), let f = dlsym(sky, "CGSCopyActiveMenuBarDisplayIdentifier") else { return "?" }
    let conn = unsafeBitCast(c, to: (@convention(c) () -> Int32).self)(), id = unsafeBitCast(f, to: (@convention(c) (Int32) -> Unmanaged<CFString>?).self)(conn)?.takeRetainedValue() as String? ?? "-"
    for (i, s) in NSScreen.screens.enumerated() {
        let n = s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as! CGDirectDisplayID
        if let u = CGDisplayCreateUUIDFromDisplayID(n)?.takeRetainedValue(), CFUUIDCreateString(nil, u) as String == id { return "\(i + 1)" }
    }
    return id
}
switch a[1] {
case "click":
    let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left))
        usleep(90_000)
    }
case "move":
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: Double(a[2])!, y: Double(a[3])!), mouseButton: .left))
case "key":
    var flags: CGEventFlags = []
    if a.contains("cmd") { flags.insert(.maskCommand) }
    if a.contains("opt") { flags.insert(.maskAlternate) }
    if a.contains("ctrl") { flags.insert(.maskControl) }
    if a.contains("shift") { flags.insert(.maskShift) }
    if a.contains("fn") { flags.insert(.maskSecondaryFn) }
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(a[2])!, keyDown: down)
        e?.flags = flags
        post(e)
        usleep(50_000)
    }
    let release = CGEvent(keyboardEventSource: nil, virtualKey: 55, keyDown: false) // or the next click is a command-click
    release?.flags = []
    post(release)
case "row":
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    guard let w = list.first(where: { $0["kCGWindowOwnerPID"] as! pid_t == pid_t(a[2])! && $0["kCGWindowLayer"] as! Int == 103 }) else { exit(1) }
    let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
    let p = CGPoint(x: b.minX + 90, y: b.minY + 640)
    print(clock.string(from: Date()), "panel \(b), click \(p)")
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
        usleep(90_000)
    }
case "open":
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    exit(list.contains { $0["kCGWindowOwnerPID"] as! pid_t == pid_t(a[2])! && $0["kCGWindowLayer"] as! Int == 103 } ? 0 : 1)
case "state": // one line: the front app, each app's windows, which apps are hidden, the icons
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    let pid = pid_t(a[2])!
    var apps: [String] = [], bar = false, shield = false, ours = 0
    for w in list {
        let layer = w["kCGWindowLayer"] as! Int, owner = w["kCGWindowOwnerName"] as? String ?? "?"
        if w["kCGWindowOwnerPID"] as! pid_t == pid { ours += 1 } else if layer == 24 { if owner == "Window Server" { bar = true } } else if layer >= 0 && layer != 20 && owner != "Window Server" { apps.append("\(owner):\(layer)") }
        if w["kCGWindowName"] as? String == "Display Safe Area Inset Shield" { shield = true }
    }
    let hidden = NSWorkspace.shared.runningApplications.filter { $0.isHidden }.compactMap { $0.localizedName }
    let icons = UserDefaults(suiteName: "com.apple.WindowManager")!
    print(clock.string(from: Date()), a.dropFirst(3).joined(separator: " "), "| front", NSWorkspace.shared.frontmostApplication?.localizedName ?? "-", "| windows", apps.joined(separator: ","), "| bar", bar, "| shield", shield, "| hidden", hidden.joined(separator: ","), "| icons off", icons.object(forKey: "StandardHideDesktopIcons") ?? "-", icons.object(forKey: "HideDesktop") ?? "-", "| ours", ours, "| screen", NSScreen.main?.frame.size ?? .zero)
case "display": // another resolution, for as long as this runs
    let d = CGMainDisplayID(), now = CGDisplayCopyDisplayMode(d)!
    let modes = (CGDisplayCopyAllDisplayModes(d, nil) as! [CGDisplayMode]).filter { $0.width != now.width && $0.width >= 800 }
    guard let other = modes.first else { print("one mode only"); exit(1) }
    var config: CGDisplayConfigRef?
    CGBeginDisplayConfiguration(&config)
    CGConfigureDisplayWithDisplayMode(config, d, other, nil)
    print("display", now.width, now.height, "->", other.width, other.height, CGCompleteDisplayConfiguration(config, .forAppOnly).rawValue)
    Thread.sleep(forTimeInterval: Double(a[2])!)
case "hover": // the menu bar of a full-screen space comes down for the pointer
    for y in [40.0, 10, 2, 0, 0] {
        post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: Double(a[2])!, y: y), mouseButton: .left))
        usleep(60_000)
    }
case "tab": // command-tab
    for (key, down) in [(55, true), (48, true), (48, false), (55, false)] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(key), keyDown: down)
        if key == 48 || down { e?.flags = .maskCommand }
        post(e); usleep(150_000)
    }
case "type":
    for c in a[2] {
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)
            var u = Array(String(c).utf16); e?.keyboardSetUnicodeString(stringLength: u.count, unicodeString: &u)
            e?.flags = []; post(e); usleep(30_000)
        }
    }
case "say":
    print(clock.string(from: Date()), a.dropFirst(2).joined(separator: " "))
case "watch":
    setvbuf(stdout, nil, _IOLBF, 0)
    let pid = pid_t(a[2])!, until = Date().addingTimeInterval(Double(a[3])!)
    var last = ""
    Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { _ in
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
        var apps: [String] = [], ours: [String] = [], bar = ""
        for w in list {
            let layer = w["kCGWindowLayer"] as! Int, owner = w["kCGWindowOwnerName"] as? String ?? "?"
            if w["kCGWindowOwnerPID"] as! pid_t == pid {
                ours.append("\(layer)@\(String(format: "%.1f", w["kCGWindowAlpha"] as? Double ?? -1))")
            } else if layer == 24 {
                let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
                bar += " \(owner):\(Int(b.minY))@\(String(format: "%.1f", w["kCGWindowAlpha"] as? Double ?? -1))"
            } else if layer == 0, !apps.contains(owner) {
                apps.append(owner)
            }
        }
        let front = (NSWorkspace.shared.frontmostApplication?.localizedName ?? "-") + ", bar " + (NSWorkspace.shared.menuBarOwningApplication?.localizedName ?? "-")
        let policy = NSRunningApplication(processIdentifier: pid)?.activationPolicy.rawValue ?? -1
        let line = "display \(activeDisplay()) | front \(front) | policy \(policy) | [\(apps.joined(separator: ","))] | ours \(ours.sorted().joined(separator: " ")) | bar\(bar)"
        if line != last { print(clock.string(from: Date()), line); last = line }
        if Date() > until { exit(0) }
    }
    RunLoop.main.run()
case "icon": // the middle of the app's menu bar icon, from the top left
    var bar: CFTypeRef?, kids: CFTypeRef?, at: CFTypeRef?, size: CFTypeRef?, p = CGPoint.zero, z = CGSize.zero
    AXUIElementCopyAttributeValue(AXUIElementCreateApplication(pid_t(a[2])!), "AXExtrasMenuBar" as CFString, &bar)
    guard let bar else { print("no icon"); exit(1) }
    AXUIElementCopyAttributeValue(bar as! AXUIElement, kAXChildrenAttribute as CFString, &kids)
    guard let icon = (kids as? [AXUIElement])?.first else { print("no icon"); exit(1) }
    AXUIElementCopyAttributeValue(icon, kAXPositionAttribute as CFString, &at); AXUIElementCopyAttributeValue(icon, kAXSizeAttribute as CFString, &size)
    AXValueGetValue(at as! AXValue, .cgPoint, &p); AXValueGetValue(size as! AXValue, .cgSize, &z)
    print(p.x + z.width / 2, p.y + z.height / 2)
case "ours": // every window of the app on screen: layer, place, opacity
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    for w in list where w["kCGWindowOwnerPID"] as! pid_t == pid_t(a[2])! {
        let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
        print("   layer", w["kCGWindowLayer"]!, "at", Int(b.minX), Int(b.minY), "size", Int(b.width), Int(b.height), "alpha", w["kCGWindowAlpha"]!)
    }
case "list": // every window on screen that is seen, front to back: layer, owner, place, opacity
    for w in CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]] {
        let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!, layer = w["kCGWindowLayer"] as! Int
        if layer != 25 && layer != 24 { print("     ", layer, w["kCGWindowOwnerName"] as? String ?? "?", Int(b.minX), Int(b.minY), Int(b.width), Int(b.height), "alpha", w["kCGWindowAlpha"]!) }
    }
case "frames": // every change of the app windows and overviews, as fast as the list can be read: <seconds>
    let begin = Date(); var last = "", reads = 0
    while Date().timeIntervalSince(begin) < Double(a[2])! {
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
        reads += 1
        let line = list.filter { (0...19).contains($0["kCGWindowLayer"] as! Int) }.map { w in
            let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!, alpha = w["kCGWindowAlpha"] as? Double ?? -1
            return "\(w["kCGWindowLayer"]!) \(w["kCGWindowOwnerName"] as? String ?? "?")#\(w["kCGWindowNumber"]!) \(b.minX) \(b.minY) \(b.width) \(b.height)\(alpha == 1 ? "" : " alpha \(alpha)")"
        }.joined(separator: "\n    ")
        if line != last { print(String(format: "+%.3f", Date().timeIntervalSince(begin)) + "\n    " + line); last = line }
        usleep(4000)
    }
    print(reads, "reads")
case "ax": // what Accessibility says about the windows of an app
    for app in NSWorkspace.shared.runningApplications where app.localizedName == a[2] {
        var windows: CFTypeRef?; AXUIElementCopyAttributeValue(AXUIElementCreateApplication(app.processIdentifier), kAXWindowsAttribute as CFString, &windows)
        for w in windows as? [AXUIElement] ?? [] {
            var at: CFTypeRef?, size: CFTypeRef?, small: CFTypeRef?, p = CGPoint.zero, z = CGSize.zero
            AXUIElementCopyAttributeValue(w, kAXPositionAttribute as CFString, &at); AXUIElementCopyAttributeValue(w, kAXSizeAttribute as CFString, &size); AXUIElementCopyAttributeValue(w, kAXMinimizedAttribute as CFString, &small)
            if let at { AXValueGetValue(at as! AXValue, .cgPoint, &p) }; if let size { AXValueGetValue(size as! AXValue, .cgSize, &z) }
            print("      ax", a[2], p.x, p.y, z.width, z.height, "minimised", small ?? "-" as CFString)
        }
    }
case "walls":
    for s in NSScreen.screens { print("   ", s.localizedName, s.frame, "x\(s.backingScaleFactor)", NSWorkspace.shared.desktopImageURL(for: s)?.lastPathComponent ?? "-") }
case "buttons": // is the left button down, as the system and as this session see it
    print("  button down: hid", CGEventSource.buttonState(.hidSystemState, button: .left), "session", CGEventSource.buttonState(.combinedSessionState, button: .left), "AppKit", NSEvent.pressedMouseButtons)
case "drag":
    let v = a[2...5].map { Double($0)! }, from = CGPoint(x: v[0], y: v[1])
    func mouse(_ t: CGEventType, _ p: CGPoint) { post(CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)); usleep(16_000) }
    mouse(.mouseMoved, from); usleep(200_000); mouse(.leftMouseDown, from); usleep(200_000)
    for i in 1...60 { let k = Double(i) / 60; mouse(.leftMouseDragged, CGPoint(x: v[0] + (v[2] - v[0]) * k, y: v[1] + (v[3] - v[1]) * k)) }
    usleep(300_000); mouse(.leftMouseUp, CGPoint(x: v[2], y: v[3]))
case "hold": // x y, a place on the way, seconds to stay there with the button down, x y
    let v = a[2...8].map { Double($0)! }
    func mouse(_ t: CGEventType, _ x: Double, _ y: Double) { post(CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: CGPoint(x: x, y: y), mouseButton: .left)); usleep(16_000) }
    func way(_ x0: Double, _ y0: Double, _ x1: Double, _ y1: Double) { for i in 1...30 { let k = Double(i) / 30; mouse(.leftMouseDragged, x0 + (x1 - x0) * k, y0 + (y1 - y0) * k) } }
    mouse(.mouseMoved, v[0], v[1]); usleep(200_000); mouse(.leftMouseDown, v[0], v[1]); usleep(200_000)
    way(v[0], v[1], v[2], v[3]); usleep(UInt32(v[4] * 1e6)); way(v[2], v[3], v[5], v[6]); usleep(300_000); mouse(.leftMouseUp, v[5], v[6]); usleep(300_000)
case "place": // moves the first window of the app with this name: x y w h
    let app = NSWorkspace.shared.runningApplications.first { $0.localizedName == a[2] }!
    var windows: CFTypeRef?; AXUIElementCopyAttributeValue(AXUIElementCreateApplication(app.processIdentifier), kAXWindowsAttribute as CFString, &windows)
    guard let w = (windows as? [AXUIElement])?.first else { print("no window of", a[2]); exit(1) }
    var at = CGPoint(x: Double(a[3])!, y: Double(a[4])!), size = CGSize(width: Double(a[5])!, height: Double(a[6])!)
    let moved = AXUIElementSetAttributeValue(w, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &at)!).rawValue
    let sized = AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!).rawValue
    print("placed", a[2], at, size, moved, sized)
case "wheel": // x y pixels down
    post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: Double(a[2])!, y: Double(a[3])!), mouseButton: .left)); usleep(150_000)
    for _ in 0..<10 { post(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(-Int(a[4])! / 10), wheel2: 0, wheel3: 0)); usleep(20_000) }
case "scan": // <pid> x0 y0 x1 y1 steps: moves the pointer and prints each object panel that comes under it
    let v = a[3...6].map { Double($0)! }, steps = Int(a[7])!
    var last = CGRect.null
    for i in 0...steps {
        let k = Double(i) / Double(steps), p = CGPoint(x: v[0] + (v[2] - v[0]) * k, y: v[1] + (v[3] - v[1]) * k)
        post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)); usleep(70_000)
        for w in CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]] where w["kCGWindowOwnerPID"] as! pid_t == pid_t(a[2])! {
            let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
            if b.width < 700, b.height < 700, b.contains(p), b != last, ![25, 103].contains(w["kCGWindowLayer"] as! Int) { last = b; print(Int(p.x), Int(p.y), Int(b.minX), Int(b.minY), Int(b.width), Int(b.height), w["kCGWindowLayer"]!) }
        }
    }
case "button": // the middle of a button in the front window of this owner, or with "-" an empty place of the window
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
    guard let w = list.first(where: { $0["kCGWindowOwnerName"] as? String == a[2] }) else { exit(1) }
    let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
    if a[3] == "-" { print(b.minX + 24, b.minY + 24); exit(0) }
    func value(_ e: AXUIElement, _ key: String) -> CFTypeRef? { var v: CFTypeRef?; AXUIElementCopyAttributeValue(e, key as CFString, &v); return v }
    func find(_ e: AXUIElement) -> AXUIElement? {
        if value(e, kAXRoleAttribute) as? String == kAXButtonRole, value(e, kAXTitleAttribute) as? String == a[3] { return e }
        for child in value(e, kAXChildrenAttribute) as? [AXUIElement] ?? [] { if let hit = find(child) { return hit } }
        return nil
    }
    guard let hit = find(AXUIElementCreateApplication(w["kCGWindowOwnerPID"] as! pid_t)) else { exit(1) }
    var p = CGPoint.zero, z = CGSize.zero
    AXValueGetValue(value(hit, kAXPositionAttribute) as! AXValue, .cgPoint, &p); AXValueGetValue(value(hit, kAXSizeAttribute) as! AXValue, .cgSize, &z)
    print(p.x + z.width / 2, p.y + z.height / 2)
case "top": // x y seconds: which window a click at this place would reach, looked up again and again; each change with its time
    _ = NSApplication.shared
    let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!), begin = Date(); var last = ""
    let q = CGPoint(x: p.x, y: NSScreen.screens[0].frame.height - p.y)
    repeat {
        let n = NSWindow.windowNumber(at: q, belowWindowWithWindowNumber: 0)
        let w = (CGWindowListCopyWindowInfo([.optionIncludingWindow], CGWindowID(max(0, n))) as? [[String: Any]])?.first
        let ours = (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]).filter { w in
            let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
            return w["kCGWindowOwnerName"] as? String == "Mistle" && b.width < 700 && b.height < 700 && b.contains(p) }.map { "\($0["kCGWindowNumber"]!)/\($0["kCGWindowLayer"]!)" }
        let now = "\(w?["kCGWindowOwnerName"] ?? "?") \(n) layer \(w?["kCGWindowLayer"] ?? "?"), our panels here \(ours)"
        if now != last { print(String(format: "    %4.0f ms ", Date().timeIntervalSince(begin) * 1000) + now); last = now }
        usleep(5000)
    } while Date().timeIntervalSince(begin) < Double(a[4])!
case "latency": // <pid> x y times: how long after the pointer jumps there an object panel of the app is under it
    let p = CGPoint(x: Double(a[3])!, y: Double(a[4])!), away = CGPoint(x: NSScreen.screens[0].frame.width - 30, y: 200)
    func jump(_ to: CGPoint) { post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: to, mouseButton: .left)) }
    func there() -> Bool {
        (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]).contains { w in
            let b = CGRect(dictionaryRepresentation: w["kCGWindowBounds"] as! CFDictionary)!
            return w["kCGWindowOwnerPID"] as! pid_t == pid_t(a[2])! && b.width < 700 && b.height < 700 && b.contains(p) && ![25, 103].contains(w["kCGWindowLayer"] as! Int)
        }
    }
    func wait(_ wanted: Bool, _ most: Double) -> String {
        let begin = Date(); var reads = 0
        while Date().timeIntervalSince(begin) < most { reads += 1; if there() == wanted { return String(format: "%.0f ms", Date().timeIntervalSince(begin) * 1000) }; usleep(2000) }
        return "never in \(most) s"
    }
    jump(away); usleep(800_000)
    for i in 1...Int(a[5])! { jump(p); let on = wait(true, 5); usleep(400_000); jump(away); let off = wait(false, 5); usleep(700_000); print("  hover \(i): comes after \(on), goes after \(off)") }
case "active": print(activeDisplay())
case "width": print(Int(NSScreen.screens[0].frame.width))
default: exit(2)
}
