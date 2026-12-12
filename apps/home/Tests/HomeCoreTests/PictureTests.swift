import AppKit
import SwiftUI
import XCTest

@testable import HomeCore

/// Draws Home's views without a screen into target/stills.
@MainActor
final class PictureTests: XCTestCase {
    static let state = AgentState(
        densities: ["Very light", "Light", "Moderate", "Heavy", "Very heavy"],
        winds: ["Calm", "Breeze", "Windy", "Blizzard"], density: "Light", wind: "Breeze", paused: false,
        status: "Snowing", dockSupport: .estimated, keepWindowsClean: false,
        screens: [
            Screen(key: "610-a050-0", name: "Built-in Retina Display", on: true),
            Screen(key: "4c2d-7193-4b0e1a2f", name: "LG UltraFine", on: false),
        ], previewing: false, wallpaper: false, wallpaperAvailable: true)

    static let stills = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("../../target/stills").standardized

    /// The view drawn at its own size, saved as `home_<name>.png`.
    func draw(_ view: some View, _ name: String) throws {
        _ = NSApplication.shared
        let host = NSHostingView(rootView: view.environment(\.colorScheme, .light))
        host.frame = CGRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        try FileManager.default.createDirectory(at: Self.stills, withIntermediateDirectories: true)
        let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
        try png.write(to: Self.stills.appendingPathComponent("home_\(name).png"))
        XCTAssertGreaterThan(host.bounds.width, 100)
        XCTAssertGreaterThan(host.bounds.height, 100)
    }

    func testTheSettingsWindow() throws {
        try draw(SettingsView(agent: Agent(showing: Self.state)) {}.frame(height: 860), "settings")
    }

    func testTheSettingsWithoutAnAgent() throws {
        try draw(SettingsView(agent: Agent(path: "")) {}, "not_running")
    }

    func testTheTourPages() throws {
        let agent = Agent(showing: Self.state)
        for page in 0..<6 {
            try draw(TourView(agent: agent, startingAt: page) {}, "tour_\(page)")
        }
    }
}
