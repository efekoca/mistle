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
        XCTAssertEqual(VisitorControls(state)?.status, "Resume snowfall to invite Hesper.")
        state.hesperRunning = false
        XCTAssertEqual(VisitorControls(state)?.status, "Resume snowfall to invite Hesper.")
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
        for tab in SettingsTab.allCases {
            try render(tab, state: state, height: 420, name: tab.rawValue.lowercased())
        }
        try render(.objects, state: state, height: 640, name: "objects_ready")
        state.hesperRunning = true
        try render(.objects, state: state, height: 640, name: "objects_visiting")
    }

    private func render(_ tab: SettingsTab, state: AgentState, height: CGFloat, name: String) throws {
        try FileManager.default.createDirectory(at: PictureTests.stills, withIntermediateDirectories: true)
        for scheme in [ColorScheme.light, .dark] {
            let view = SettingsTabs(
                state: state, problem: tab == .general ? "Could not save settings." : nil,
                selection: .constant(tab), send: { _ in XCTFail("Rendering sent a command") },
                openTour: { XCTFail("Rendering opened the tour") }
            )
            .frame(width: 460, height: height)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.colorScheme, scheme)
            let host = NSHostingView(rootView: view)
            host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
            host.frame = CGRect(origin: .zero, size: host.fittingSize)
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(host.bounds.size, CGSize(width: 460, height: height))
            let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: rep)
            let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
            let file = "home_tabs_\(name)_\(scheme == .light ? "light" : "dark").png"
            try png.write(to: PictureTests.stills.appendingPathComponent(file))
        }
    }
}
