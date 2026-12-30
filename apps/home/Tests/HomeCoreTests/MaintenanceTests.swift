import SwiftUI
import XCTest

@testable import HomeCore

@MainActor
final class MaintenanceTests: XCTestCase {
    func testDefaultResetChoiceSendsNothing() {
        XCTAssertEqual(ResetChoice.defaultChoice, .cancel)
        XCTAssertNil(ResetChoice.defaultChoice.command)
        XCTAssertEqual(ResetChoice.allCases.compactMap(\.command), [.resetEffects])
    }

    func testRemovalWaitsForEachReplyAndForWallpaperConfirmation() {
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = ["external"]
        let flow = RemovalFlow()
        XCTAssertEqual(flow.start(), .setLaunchAtLogin(false))
        XCTAssertNil(flow.start())
        flow.receive(state)
        flow.skip()
        XCTAssertEqual(flow.current, .login)
        state.applied = .setLaunchAtLogin(false)
        flow.receive(state)
        XCTAssertEqual(flow.start(), .setWallpaper(false))
        state.applied = .setWallpaper(false)
        state.wallpaperChanging = true
        flow.receive(state)
        XCTAssertEqual(flow.results[.wallpaper], .confirming)
        XCTAssertFalse(flow.canContinue)
        state.applied = nil
        state.wallpaperRestoreKeys = []
        flow.receive(state)
        XCTAssertTrue(flow.busy)
        state.wallpaperChanging = nil
        flow.receive(state)
        XCTAssertEqual(flow.start(), .setPaused(true))
        state.paused = true
        state.breakUntilMs = 10_000
        state.pausedManually = false
        state.applied = .setPaused(true)
        flow.receive(state)
        XCTAssertTrue(flow.canContinue)
        XCTAssertFalse(flow.complete)
        XCTAssertEqual(flow.start(), .setPaused(true))
        state.pausedManually = true
        flow.receive(state)
        XCTAssertTrue(flow.complete)
        XCTAssertEqual(flow.start(), .quit)
        flow.fail("Still changing wallpaper")
        XCTAssertFalse(flow.canContinue)
        XCTAssertEqual(flow.start(), .quit)
    }

    func testChangesInTheMenuInvalidateACompletedStep() {
        let flow = RemovalFlow()
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = []
        state.paused = true
        for _ in 0..<3 {
            state.applied = flow.start()
            flow.receive(state)
        }
        XCTAssertTrue(flow.complete)
        state.applied = nil
        state.paused = false
        flow.receive(state)
        XCTAssertFalse(flow.complete)
    }

    func testFailedOrSkippedStepsStayVisible() {
        let flow = RemovalFlow()
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = true
        state.applied = flow.start()
        flow.receive(state)
        XCTAssertTrue(flow.canContinue)
        XCTAssertEqual(flow.current, .login)
        XCTAssertEqual(flow.start(), .setLaunchAtLogin(false))
        flow.fail("Login unavailable")
        flow.skip()
        state.wallpaperRestoreKeys = ["offline"]
        state.wallpaperChanging = true
        state.applied = flow.start()
        flow.receive(state)
        flow.fail("Couldn’t save restore record")
        state.wallpaperChanging = nil
        flow.receive(state)
        XCTAssertEqual(flow.results[.wallpaper], .failed("Couldn’t save restore record"))
        flow.skip()
        XCTAssertEqual(flow.start(), .setPaused(true))
        flow.fail("Disk full")
        flow.skip()
        XCTAssertEqual(flow.results[.login], .failed("Login unavailable"))
        XCTAssertEqual(flow.results[.pause], .failed("Disk full"))
        XCTAssertEqual(flow.current, .quit)
        XCTAssertFalse(flow.complete)
    }

    func testPendingImagesCanBeRetriedAfterReconnectOrSpaceSwitch() {
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = [state.screens[1].key, "missing"]
        let flow = RemovalFlow()
        state.applied = flow.start()
        flow.receive(state)
        state.applied = flow.start()
        flow.receive(state)
        XCTAssertEqual(flow.results[.wallpaper], .pending)
        XCTAssertTrue(flow.pending[0].contains(state.screens[1].name))
        XCTAssertTrue(flow.pending[1].contains("missing"))
        XCTAssertTrue(flow.canContinue)
        // Two displays of one model need instructions that can be told apart.
        let twins = ["a", "b"].map { Screen(key: $0, name: "Studio Display", on: true) }
        var pair = state
        pair.screens = twins
        pair.wallpaperRestoreKeys = twins.map(\.key)
        flow.receive(pair)
        XCTAssertTrue(flow.pending[0].hasPrefix("Studio Display: "))
        XCTAssertTrue(flow.pending[1].hasPrefix("Studio Display (2): "))
        state.wallpaperRestoreKeys = ["missing"]
        state.applied = flow.start()
        XCTAssertEqual(state.applied, .setWallpaper(false))
        flow.receive(state)
        XCTAssertEqual(flow.pending.count, 1)
        flow.skip()
        XCTAssertEqual(flow.start(), .setPaused(true))
        state.applied = nil
        state.wallpaperRestoreKeys = []
        flow.receive(state)
        XCTAssertEqual(flow.current, .pause)
        XCTAssertTrue(flow.busy)
        XCTAssertTrue(flow.pending.isEmpty)
        XCTAssertFalse(flow.complete)
    }
}

extension AgentTests {
    func testRemovalIgnoresBroadcastBeforeErrorAndSurvivesDisconnect() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = []
        func say(_ message: Message) throws {
            fake.say(String(decoding: try Wire.encoder().encode(message), as: UTF8.self))
        }
        agent.connect()
        await Task.detached { fake.accept() }.value
        try say(.state(state))
        await until { agent.state != nil }
        let flow = RemovalFlow()
        agent.removal = flow
        agent.send(try XCTUnwrap(flow.start()))
        let line = await Task.detached { fake.hear() }.value
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Data(line.utf8)), .setLaunchAtLogin(false))
        try say(.state(state))
        try say(.error("Login denied"))
        await until { !flow.busy }
        XCTAssertEqual(flow.results[.login], .failed("Login denied"))
        agent.send(try XCTUnwrap(flow.start()))
        state.applied = .setLaunchAtLogin(false)
        try say(.state(state))
        await until { flow.current == .wallpaper }
        XCTAssertEqual(flow.current, .wallpaper)
        agent.send(try XCTUnwrap(flow.start()))
        fake.leave()
        await until { agent.state == nil }
        XCTAssertTrue(flow.canContinue)
        XCTAssertFalse(flow.complete)
    }
}

extension AgentTests {
    final class Quitter: NSObject, NSApplicationDelegate {
        var asked = 0
        func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
            asked += 1
            return .terminateCancel
        }
    }

    func testQuittingInTheGuideClosesHomeUnderTheOpenSheet() async throws {
        let quitter = Quitter()
        NSApplication.shared.delegate = quitter
        defer { NSApplication.shared.delegate = nil }
        // A sheet brings its window on screen, so both are clear.
        let windows = (0..<2).map { _ in
            let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 1, height: 1), styleMask: .borderless,
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.backgroundColor = .clear
            window.hasShadow = false
            return window
        }
        windows[0].beginSheet(windows[1]) { _ in }
        defer {
            windows[0].endSheet(windows[1])
            windows[0].close()
        }

        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        var state = PictureTests.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = []
        state.paused = true
        agent.connect()
        await Task.detached { fake.accept() }.value
        fake.say(String(decoding: try Wire.encoder().encode(Message.state(state)), as: UTF8.self))
        await until { agent.state != nil }
        let flow = RemovalFlow()
        for _ in 0..<3 {
            state.applied = flow.start()
            flow.receive(state)
        }
        agent.removal = flow
        agent.send(try XCTUnwrap(flow.start()))
        let line = await Task.detached { fake.hear() }.value
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Data(line.utf8)), .quit)
        XCTAssertNotNil(windows[0].attachedSheet)
        XCTAssertEqual(quitter.asked, 0)
        fake.leave()
        await until { agent.state == nil }
        XCTAssertEqual(quitter.asked, 1)
    }
}

extension PictureTests {
    func testRemovalGuidePictures() throws {
        let flow = RemovalFlow()
        var state = Self.state
        state.launchAtLoginRequiresApproval = false
        state.wallpaperRestoreKeys = [state.screens[1].key, "610-a050-9"]
        func render(_ name: String, _ scheme: ColorScheme = .light, scale: CGFloat = 1) throws {
            let view = RemovalSheet(flow: flow, agent: Agent(showing: state)).environment(\.homeTextScale, scale)
            XCTAssertEqual(try draw(view, "removal_\(name)", scheme: scheme).width, 440)
        }
        try render("start")
        state.applied = flow.start()
        flow.receive(state)
        state.applied = flow.start()
        flow.receive(state)
        try render("pending", .dark)
        try render("pending_large", scale: 1.4)
        flow.skip()
        state.applied = flow.start()
        flow.fail(tr("Couldn’t save your settings. Changes may be lost when Mistle quits."))
        try render("failure")
        state.applied = flow.start()
        state.paused = true
        state.wallpaperRestoreKeys = []
        flow.receive(state)
        XCTAssertTrue(flow.complete)
        try render("ready")
    }
}
