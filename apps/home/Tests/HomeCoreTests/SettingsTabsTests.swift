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
        try FileManager.default.createDirectory(at: PictureTests.stills, withIntermediateDirectories: true)
        for tab in SettingsTab.allCases {
            for scheme in [ColorScheme.light, .dark] {
                let view = SettingsTabs(
                    state: state, problem: tab == .general ? "Could not save settings." : nil,
                    selection: .constant(tab), send: { _ in XCTFail("Rendering sent a command") },
                    openTour: { XCTFail("Rendering opened the tour") }
                )
                .frame(width: 460, height: 420)
                .background(Color(nsColor: .windowBackgroundColor))
                .environment(\.colorScheme, scheme)
                let host = NSHostingView(rootView: view)
                host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
                host.frame = CGRect(origin: .zero, size: host.fittingSize)
                host.layoutSubtreeIfNeeded()
                XCTAssertEqual(host.bounds.size, CGSize(width: 460, height: 420))
                let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                host.cacheDisplay(in: host.bounds, to: rep)
                let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
                let name = "home_tabs_\(tab.rawValue.lowercased())_\(scheme == .light ? "light" : "dark").png"
                try png.write(to: PictureTests.stills.appendingPathComponent(name))
            }
        }
    }
}
