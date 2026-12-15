import AppKit
import SwiftUI
import XCTest

@testable import HomeCore

@MainActor
final class SettingsTabsTests: XCTestCase {
    func testObjectCapabilities() throws {
        var state = PictureTests.state
        state.wallpaperAvailable = false
        let legacy: [SettingsTab] = [.snow, .wallpaper, .general]
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.treeSize = 100
        state.snowplowAuto = false
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.snowplowRunning = false
        state.snowplowAvailable = false
        XCTAssertEqual(SettingsTab.available(in: state), [.snow, .objects, .wallpaper, .general])
        state.snowplowAuto = nil
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.tree = TreeDesign()
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
    }

    func testVisitorCapabilityAppearsAndDisappears() {
        var state = PictureTests.state
        state.hesperRunning = false
        XCTAssertFalse(SettingsTab.available(in: state).contains(.objects))
        state.hesperAvailable = false
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        state.hesperRunning = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testWindowLayerAloneMakesObjectsAvailable() {
        var state = PictureTests.state
        state.paused = true
        for layer in ObjectLayer.allCases {
            state.objectLayer = layer
            XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        }
        state.objectLayer = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testSnowmanStyleAloneMakesObjectsAvailable() {
        var state = PictureTests.state
        state.snowmanStyle = .plain
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        state.snowmanStyle = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testSnowballRemovalAndObjectWarning() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        XCTAssertNil(SnowballRemoval(state))
        state.windResting = false
        XCTAssertTrue(try XCTUnwrap(SnowballRemoval(state)).offerAll)
        state.windResting = nil
        state.objectsError = "Couldn’t save desktop positions. There’s no space left on this Mac."
        XCTAssertTrue(SettingsTab.available(in: state).contains(.objects))
        state.snowballs = Snowballs(loose: 0, snowmen: 0)
        XCTAssertTrue(try XCTUnwrap(SnowballRemoval(state)).empty)
        state.snowballs = Snowballs(loose: 0, snowmen: 1)
        let single = try XCTUnwrap(SnowballRemoval(state))
        XCTAssertFalse(single.empty)
        XCTAssertFalse(single.offerAll)
        XCTAssertTrue(single.message.contains("under your pointer"))
        state.snowballs = Snowballs(loose: 1, snowmen: 1)
        let multiple = try XCTUnwrap(SnowballRemoval(state))
        XCTAssertTrue(multiple.offerAll)
        XCTAssertTrue(multiple.message.contains("disconnected screens"))
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        try render(.objects, state: state, width: 340, height: 560, name: "objects_warning")
        state.screens.removeLast()
        XCTAssertFalse(try XCTUnwrap(SnowballRemoval(state)).offerAll)
    }

    func testVisitorAndSnowplowTransitions() throws {
        var state = PictureTests.state
        state.snowplowAuto = true
        state.snowplowRunning = false
        state.snowplowAvailable = true
        state.hesperRunning = false
        state.hesperAvailable = true
        let ready = try XCTUnwrap(VisitorControls(state))
        XCTAssertNil(ready.status)
        XCTAssertTrue(ready.hint.contains("one screen"))

        state.hesperRunning = true
        XCTAssertEqual(VisitorControls(state)?.status, "Hesper is visiting…")
        let plow = try XCTUnwrap(SnowplowControls(state))
        XCTAssertEqual(plow.status, "Wait for Hesper to finish visiting.")
        XCTAssertTrue(plow.automatic)
        state.hesperAvailable = false
        XCTAssertEqual(VisitorControls(state)?.status, "Waiting for snow on an active display.")
        state.hesperAvailable = true
        XCTAssertEqual(VisitorControls(state)?.status, "Hesper is visiting…")
        state.paused = true
        XCTAssertEqual(VisitorControls(state)?.status, "Resume effects to invite Hesper.")
        state.hesperRunning = false
        XCTAssertEqual(VisitorControls(state)?.status, "Resume effects to invite Hesper.")
        state.paused = false
        state.hesperAvailable = false
        XCTAssertEqual(VisitorControls(state)?.status, "Waiting for snow on an active display.")
        state.snowplowRunning = true
        let blocked = try XCTUnwrap(VisitorControls(state))
        XCTAssertEqual(blocked.status, "Wait for the snowplow to finish.")
        XCTAssertTrue(blocked.hint.isEmpty, "A disabled action's status must be separate from optional VoiceOver hints")
        state.snowplowRunning = false
        state.hesperAvailable = true
        let recovered = try XCTUnwrap(VisitorControls(state))
        XCTAssertNil(recovered.status)
        XCTAssertEqual(recovered.hint, ready.hint)
        XCTAssertNil(try XCTUnwrap(SnowplowControls(state)).status)
    }

    func testKnownPauseReasonsReplaceGenericWaitingMessage() throws {
        var state = PictureTests.state
        state.snowplowAuto = false
        state.snowplowRunning = false
        state.snowplowAvailable = false
        state.hesperRunning = false
        state.hesperAvailable = false

        let cases: [(status: String, expected: String)] = [
            ("Off on every screen", "Turn on a display in Snow."),
            ("Paused for game", "Paused while a game is active."),
            ("Paused for game · Settings not saved", "Paused while a game is active."),
            ("Paused for thermal limit", "Paused while this Mac cools down."),
            ("Paused for full screen", "Paused while an app is in full screen."),
            ("Paused for Mission Control", "Paused during Mission Control."),
            ("Starting", "Waiting for displays to start."),
            ("Paused", "Effects are paused on every display."),
            ("Snowing", "Waiting for snow on an active display."),
        ]
        for (status, expected) in cases {
            state.status = status
            XCTAssertEqual(SnowplowControls(state)?.status, expected, "snowplow for \(status)")
            XCTAssertEqual(VisitorControls(state)?.status, expected, "visitor for \(status)")
        }

        state.status = "Snowing"
        state.screens = [
            Screen(key: "a", name: "Built-in", on: false),
            Screen(key: "b", name: "External", on: false),
        ]
        XCTAssertEqual(SnowplowControls(state)?.status, "Turn on a display in Snow.")
        XCTAssertEqual(VisitorControls(state)?.status, "Turn on a display in Snow.")
    }

    func testTourStoreRemembersCompletionInHomeDefaults() throws {
        let suite = "app.getmistle.mistle.home.tests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let store = TourStore(defaults: defaults)
        XCTAssertFalse(store.completed)
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: []))
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: ["Home", "--tour"]))

        store.markCompleted()
        XCTAssertTrue(store.completed)
        XCTAssertFalse(store.shouldShowOnLaunch(arguments: []))
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: ["Home", "--tour"]))
    }

    func testAppVersionReadsBundleInfoAndFallsBack() {
        XCTAssertEqual(AppVersion.current, AppVersion.fallback)
        XCTAssertEqual(AppVersion.fallback.displayString, "0.0.0 (dev)")
        let parsed = AppVersion.from(info: [
            "CFBundleShortVersionString": "1.2.3",
            "CFBundleVersion": "45",
        ])
        XCTAssertEqual(parsed, AppVersion(version: "1.2.3", build: "45"))
        XCTAssertEqual(parsed.displayString, "1.2.3 (45)")
        let blank = AppVersion.from(info: [
            "CFBundleShortVersionString": "  ",
            "CFBundleVersion": "",
        ])
        XCTAssertEqual(blank, AppVersion.fallback)
    }

    func testPrivacySectionCoversRequiredDisclosures() {
        let text = PrivacySection.items.map { "\($0.title): \($0.detail)" }.joined(separator: "\n").lowercased()
        for phrase in ["positions", "owner process", "titles", "pointer", "left mouse button", "frontmost", "power", "thermal", "local time", "idle time"] {
            XCTAssertTrue(text.contains(phrase), "Missing privacy disclosure for '\(phrase)'")
        }
    }

    func testSelectionSurvivesUpdatesUnlessTabDisappears() throws {
        var state = PictureTests.galleryState
        state.tree = TreeDesign()
        state.paused = true
        for tab in SettingsTab.allCases {
            XCTAssertEqual(tab.resolved(in: SettingsTab.available(in: state)), tab)
        }
        state.tree = nil
        let tabs = SettingsTab.available(in: state)
        XCTAssertEqual(SettingsTab.objects.resolved(in: tabs), .snow)
        XCTAssertEqual(SettingsTab.wallpaper.resolved(in: tabs), .wallpaper)
        XCTAssertEqual(SettingsTab.general.resolved(in: tabs), .general)
    }

    func testCompactTabs() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.tree = TreeDesign()
        state.treeSize = 100
        state.snowplowAuto = false
        state.snowplowRunning = false
        state.snowplowAvailable = true
        state.hesperRunning = false
        state.hesperAvailable = true
        try render(.objects, state: state, height: 640, name: "objects_legacy")
        state.hesperAuto = true
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        state.flakeMode = .subtle
        state.flakeSize = .small
        for tab in SettingsTab.allCases {
            try render(tab, state: state, height: 420, name: tab.rawValue.lowercased())
        }
        try render(.general, state: state, height: 780, name: "general_full")
        try render(.snow, state: state, width: 340, height: 420, name: "snow_narrow")
        state.flakeMode = .natural
        state.flakeSize = .medium
        try render(.snow, state: state, width: 340, height: 420, name: "snow_natural")
        try render(.objects, state: state, height: 640, name: "objects_ready")
        state.objectLayer = .moving
        try render(.objects, state: state, height: 640, name: "objects_moving")
        state.objectLayer = .front
        state.hesperRunning = true
        try render(.objects, state: state, height: 900, name: "objects_visiting")
        state.flakeMode = .rich
        state.paused = true
        state.status = "Paused"
        try render(.snow, state: state, height: 420, name: "snow_paused")
    }

    func testFlakePickersWhilePaused() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.paused = true
        state.status = "Paused"
        let modes = ["Natural", "Subtle", "Rich"]
        let sizes = ["Small", "Medium"]
        var sent: [Command] = []
        func snow(_ width: CGFloat = 460) -> NSView {
            host(.snow, state: state, width: width, height: 420, scheme: .light) { sent.append($0) }
        }

        let legacy = snow()
        XCTAssertNil(picker(modes, in: legacy))
        XCTAssertNil(picker(sizes, in: legacy))
        state.flakeMode = .subtle
        let modeOnly = snow()
        XCTAssertNotNil(picker(modes, in: modeOnly))
        XCTAssertNil(picker(sizes, in: modeOnly))

        state.flakeSize = .medium
        state.flakeMode = nil
        XCTAssertNil(picker(sizes, in: snow()))
        for (index, mode) in FlakeMode.allCases.enumerated() {
            state.flakeMode = mode
            let view = snow(340)
            let style = try XCTUnwrap(picker(modes, in: view))
            let size = try XCTUnwrap(picker(sizes, in: view))
            for (control, titles) in [(style, modes), (size, sizes)] {
                let frame = control.convert(control.bounds, to: view)
                XCTAssertTrue(view.bounds.contains(frame))
                XCTAssertGreaterThanOrEqual(frame.width, floor(control.intrinsicContentSize.width))
                let segments = try XCTUnwrap(control.cell?.accessibilityChildren() as? [any NSAccessibilityProtocol])
                XCTAssertEqual(segments.compactMap { $0.accessibilityLabel() }, titles)
            }
            XCTAssertTrue(style.isEnabled)
            XCTAssertEqual(style.selectedSegment, index)
            XCTAssertEqual(size.isEnabled, mode != .natural)
            XCTAssertEqual(size.selectedSegment, 1)
            XCTAssertTrue(style.sendAction(style.action, to: style.target))
            size.sendAction(size.action, to: size.target)
            XCTAssertTrue(sent.isEmpty)
            let next = (index + 1) % modes.count
            style.selectedSegment = next
            XCTAssertTrue(style.sendAction(style.action, to: style.target))
            XCTAssertEqual(sent, [.setFlakeMode(FlakeMode.allCases[next])])
            sent.removeAll()
            size.selectedSegment = 0
            size.sendAction(size.action, to: size.target)
            XCTAssertEqual(sent, mode == .natural ? [] : [.setFlakeSize(.small)])
            sent.removeAll()
        }
    }

    func testSnowmanPickerAtCompactWidths() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.objectLayer = .moving
        state.tree = TreeDesign()
        let titles = SnowmanStyle.allCases.map(\.title)
        for (width, scheme) in [(CGFloat(340), ColorScheme.dark), (460, .light)] {
            state.snowmanStyle = nil
            let legacy = host(.objects, state: state, width: width, height: 420, scheme: scheme)
            XCTAssertNil(picker(titles, in: legacy))
            XCTAssertNotNil(picker(ObjectLayer.allCases.map(\.title), in: legacy))
            for (index, style) in SnowmanStyle.allCases.enumerated() {
                state.snowmanStyle = style
                var sent: [Command] = []
                let view = host(.objects, state: state, width: width, height: 420, scheme: scheme) { sent.append($0) }
                let layer = try XCTUnwrap(picker(ObjectLayer.allCases.map(\.title), in: view))
                let snowman = try XCTUnwrap(picker(titles, in: view))
                XCTAssertEqual(snowman.selectedSegment, index)
                XCTAssertEqual(snowman.controlSize, .small)
                let frame = snowman.convert(snowman.bounds, to: view)
                XCTAssertTrue(view.bounds.contains(frame))
                XCTAssertGreaterThanOrEqual(frame.width, snowman.intrinsicContentSize.width)
                XCTAssertGreaterThan(frame.minY, layer.convert(layer.bounds, to: view).maxY)
                XCTAssertTrue(snowman.sendAction(snowman.action, to: snowman.target))
                XCTAssertTrue(sent.isEmpty)
                let next = (index + 1) % titles.count
                snowman.selectedSegment = next
                XCTAssertTrue(snowman.sendAction(snowman.action, to: snowman.target))
                XCTAssertEqual(sent, [.setSnowmanStyle(SnowmanStyle.allCases[next])])
            }
        }
    }

    private func host(_ tab: SettingsTab, state: AgentState, width: CGFloat, height: CGFloat, scheme: ColorScheme,
                      send: @escaping (Command) -> Void = { _ in XCTFail("Rendering sent a command") }) -> NSView {
        let view = SettingsTabs(
            state: state, problem: tab == .general ? "Could not save settings." : nil,
            selection: .constant(tab), send: send, openTour: { XCTFail("Rendering opened the tour") }
        )
        .frame(width: width, height: height)
        .background(Color(nsColor: .windowBackgroundColor))
        .environment(\.colorScheme, scheme)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        host.frame = CGRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(host.bounds.size, CGSize(width: width, height: height))
        return host
    }

    private func render(_ tab: SettingsTab, state: AgentState, width: CGFloat = 460, height: CGFloat, name: String) throws {
        try FileManager.default.createDirectory(at: PictureTests.stills, withIntermediateDirectories: true)
        for scheme in [ColorScheme.light, .dark] {
            let host = host(tab, state: state, width: width, height: height, scheme: scheme)
            let expected = tab == .objects ? state.objectLayer : nil
            let layer = picker(ObjectLayer.allCases.map(\.title), in: host)
            XCTAssertEqual(layer?.selectedSegment, expected.flatMap { ObjectLayer.allCases.firstIndex(of: $0) })
            let style = tab == .objects ? state.snowmanStyle : nil
            let snowman = picker(SnowmanStyle.allCases.map(\.title), in: host)
            XCTAssertEqual(snowman?.selectedSegment, style.flatMap { SnowmanStyle.allCases.firstIndex(of: $0) })
            let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: rep)
            let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
            let file = "home_tabs_\(name)_\(scheme == .light ? "light" : "dark").png"
            try png.write(to: PictureTests.stills.appendingPathComponent(file))
        }
    }

    private func picker(_ titles: [String], in view: NSView) -> NSSegmentedControl? {
        if let picker = view as? NSSegmentedControl,
           (0..<picker.segmentCount).compactMap({ picker.label(forSegment: $0) }) == titles {
            return picker
        }
        for child in view.subviews {
            if let picker = picker(titles, in: child) { return picker }
        }
        return nil
    }
}
