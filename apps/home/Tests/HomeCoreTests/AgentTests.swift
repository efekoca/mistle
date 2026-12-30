import Foundation
import Observation
import XCTest

@testable import HomeCore

/// A stand-in for the agent: one Unix socket, one client at a time.
final class FakeAgent: @unchecked Sendable {
    let path: String
    private let listener: Int32
    private var client: Int32 = -1

    init(path: String = NSTemporaryDirectory() + "dw-home-\(getpid()).sock") throws {
        self.path = path
        unlink(path)
        listener = socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(listener, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bound == 0, listen(listener, 1) == 0 else { throw POSIXError(.EADDRINUSE) }
    }

    deinit {
        close(client)
        close(listener)
        unlink(path)
    }

    func accept() {
        var pending = pollfd(fd: listener, events: Int16(POLLIN), revents: 0)
        guard poll(&pending, 1, 5_000) > 0 else {
            XCTFail("Home did not connect to the test socket")
            return
        }
        client = Darwin.accept(listener, nil, nil)
        var timeout = timeval(tv_sec: 2, tv_usec: 0)
        setsockopt(client, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(client, SOL_SOCKET, SO_SNDTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    }

    func say(_ line: String) {
        send(line + "\n")
    }

    func send(_ text: String) {
        _ = text.withCString { write(client, $0, strlen($0)) }
    }

    /// The next line Home sent.
    func hear() -> String {
        var line = [UInt8]()
        var byte: UInt8 = 0
        while read(client, &byte, 1) == 1, byte != 0x0A { line.append(byte) }
        return String(decoding: line, as: UTF8.self)
    }

    func leave() {
        close(client)
        client = -1
    }
}

@MainActor
final class AgentTests: XCTestCase {
    // These serialized socket tests receive a Turkish state in the shared protocol examples.
    override func tearDown() {
        Language.english.speak()
        super.tearDown()
    }

    func testLanguageChangesBeforePublishingTheState() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        agent.connect()
        await Task.detached { fake.accept() }.value
        var state = PictureTests.state
        for language in [Language.turkish, .english] {
            state.language = language
            withObservationTracking {
                _ = agent.state
            } onChange: {
                XCTAssertEqual(Language.spoken, language)
            }
            fake.say(String(decoding: try Wire.encoder().encode(Message.state(state)), as: UTF8.self))
            await until { agent.state?.language == language }
            XCTAssertEqual(Language.spoken, language)
        }
    }

    // Ten seconds, so a busy machine can't fail a passing test; only failures wait that long.
    func until(_ done: @escaping () -> Bool) async {
        for _ in 0..<1000 where !done() {
            try? await Task.sleep(for: .milliseconds(10))
        }
    }

    func testSaveWarningFollowsTheSharedStateButCommandErrorsStayLocal() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let saved = String(decoding: example, as: UTF8.self)
        let pending = saved.replacingOccurrences(of: #""version":3"#,
            with: #""version":3,"settings_error":"Could not save""#)
        agent.connect()
        await Task.detached { fake.accept() }.value
        fake.say(pending)
        await until { agent.state != nil }
        XCTAssertEqual(agent.problem, "Could not save")
        // The initiating client also receives an error for older versions of Home.
        fake.say(#"{"type":"error","message":"Could not save"}"#)
        fake.say(saved.replacingOccurrences(of: #""paused":false"#, with: #""paused":true"#))
        await until { agent.state?.paused == true }
        XCTAssertNil(agent.problem)
        fake.say(pending)
        await until { agent.state?.settingsError != nil }
        agent.send(.inviteHesper)
        let invite = await Task.detached { fake.hear() }.value
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Data(invite.utf8)), .inviteHesper)
        fake.say(#"{"type":"error","message":"Busy"}"#)
        await until { agent.problem?.contains("Busy") == true }
        XCTAssertEqual(agent.problem, "Could not save\nBusy",
                       "A rejected action must not hide an outstanding save warning on the Objects tab")
        fake.say(saved)
        await until { agent.state?.paused == false && agent.problem == "Busy" }
        XCTAssertEqual(agent.problem, "Busy")
        fake.say(pending)
        fake.say(saved.replacingOccurrences(of: #""paused":false"#, with: #""paused":true"#))
        await until { agent.state?.paused == true }
        XCTAssertEqual(agent.problem, "Busy")
        fake.leave()
    }

    func testVersionMismatchAndRecovery() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let state = String(decoding: example, as: UTF8.self)
        agent.connect()
        await Task.detached { fake.accept() }.value
        for version in [2, protocolVersion + 1] {
            fake.say(version == 2
                ? #"{"type":"state","version":2}"#
                : state.replacingOccurrences(of: #""version":3"#, with: #""version":4"#))
            await until { agent.incompatibleVersion != nil }
            XCTAssertEqual(agent.incompatibleVersion, version)
            XCTAssertNil(agent.state)
            fake.leave()
            await until { agent.incompatibleVersion == nil }
            XCTAssertNil(agent.incompatibleVersion)
            await Task.detached { fake.accept() }.value
        }
        fake.say(state)
        await until { agent.state != nil }
        XCTAssertNil(agent.incompatibleVersion)
        XCTAssertEqual(agent.state?.version, protocolVersion)

        fake.say(#"{"type":"state","version":3}"#)
        fake.say(#"{"type":"state","version":"2"}"#)
        fake.say(#"{"type":"state","version":2}"#)
        fake.say(#"{"type":"error","message":"received"}"#)
        await until { agent.problem != nil }
        XCTAssertEqual(agent.problem, "received")
        XCTAssertNil(agent.incompatibleVersion)
        XCTAssertEqual(agent.state?.version, protocolVersion)
    }

    func testObjectWarningIsShownOnceAndClearsAfterRecovery() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        func say(_ message: Message) throws {
            fake.say(String(decoding: try Wire.encoder().encode(message), as: UTF8.self))
        }
        var state = PictureTests.state
        let warning = "Couldn’t save desktop positions."
        state.objectsError = warning
        agent.connect()
        await Task.detached { fake.accept() }.value
        try say(.state(state))
        await until { agent.state?.objectsError == warning }
        XCTAssertEqual(agent.state?.objectsError, warning)
        try say(.error(warning))
        state.objectsError = nil
        try say(.state(state))
        await until { agent.state?.objectsError == nil }
        XCTAssertEqual(agent.state, state)
        XCTAssertNil(agent.problem)
        fake.leave()
    }

    func testRefreshOnlyWithAgentSupport() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        agent.connect()
        await Task.detached { fake.accept() }.value
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let pending = String(decoding: example, as: UTF8.self)
        fake.say(pending.replacingOccurrences(of: #""launch_at_login_requires_approval":true,"#, with: ""))
        await until { agent.state != nil }
        agent.refreshLoginStatus()
        agent.send(.setPaused(true))
        let first = await Task.detached { fake.hear() }.value
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Data(first.utf8)), .setPaused(true))

        fake.say(pending)
        await until { agent.state?.launchAtLoginRequiresApproval == true }
        agent.refreshLoginStatus()
        let refresh = await Task.detached { fake.hear() }.value
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Data(refresh.utf8)), .refresh)
        fake.say(pending
            .replacingOccurrences(of: #""launch_at_login_requires_approval":true"#, with: #""launch_at_login_requires_approval":false"#)
            .replacingOccurrences(of: #""launch_at_login":false"#, with: #""launch_at_login":true"#))
        await until { agent.state?.launchAtLogin == true }
        XCTAssertEqual(agent.state?.launchAtLogin, true)
        XCTAssertEqual(agent.state?.launchAtLoginRequiresApproval, false)
    }

    func testUnterminatedMessageIsBoundedAndTheNextConnectionStartsClean() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let state = String(decoding: example, as: UTF8.self)
        agent.connect()
        await Task.detached { fake.accept() }.value
        fake.say(state)
        await until { agent.state != nil }
        XCTAssertNotNil(agent.state)
        let half = String(repeating: "x", count: 32 * 1024)
        // The main queue must drain the socket while the test fills it.
        await Task.detached {
            fake.send(half)
            fake.send(half)
        }.value
        await until { agent.state == nil }
        XCTAssertNil(agent.state)
        fake.leave()
        await Task.detached { fake.accept() }.value
        fake.say(state)
        await until { agent.state != nil }
        XCTAssertEqual(agent.state?.version, protocolVersion)
    }

    func testHomeShowsWhatTheAgentSaysAndSendsItCommands() async throws {
        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        agent.connect()
        await Task.detached { fake.accept() }.value
        let state = String(decoding: ProtocolTests.examples.first { $0.contains(Data("\"state\"".utf8)) }!, as: UTF8.self)
        fake.say(state)
        await until { agent.state != nil }
        XCTAssertEqual(agent.state?.density, "Light")

        for sent in [Command.setWind("Calm"), .setFps(60), .setLaunchAtLogin(true)] {
            agent.send(sent)
            let heard = await Task.detached { fake.hear() }.value
            let command = try Wire.decoder().decode(Command.self, from: Data(heard.utf8))
            XCTAssertEqual(command, sent)
        }

        fake.say(#"{"type":"error","message":"unknown wind 'Gale'"}"#)
        await until { agent.problem != nil }
        XCTAssertEqual(agent.problem, "unknown wind 'Gale'")

        // A line that is not a message is passed over, and a state split across reads still arrives.
        fake.say("not json")
        let paused = state.replacingOccurrences(of: #""paused":false"#, with: #""paused":true"#)
        let half = paused.index(paused.startIndex, offsetBy: paused.count / 2)
        fake.send(String(paused[..<half]))
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(agent.state?.paused, false)
        fake.say(String(paused[half...]))
        await until { agent.state?.paused == true }
        XCTAssertEqual(agent.state?.paused, true)

        fake.leave()
        await until { agent.state == nil }
        XCTAssertNil(agent.state, "an agent that leaves takes its state with it")
    }

    func testConnectionStateTracksConnectingConnectedUnreachableAndRetry() async throws {
        let offline = Agent(path: "")
        XCTAssertEqual(offline.connectionState, .unreachable)
        XCTAssertFalse(offline.canRetry)

        let missing = Agent(path: NSTemporaryDirectory() + "dw-missing-\(UUID().uuidString).sock")
        XCTAssertEqual(missing.connectionState, .connecting)
        XCTAssertTrue(missing.canRetry)
        missing.connect()
        await until { missing.connectionState == .unreachable }
        XCTAssertEqual(missing.connectionState, .unreachable)

        let fake = try FakeAgent()
        let agent = Agent(path: fake.path)
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let state = String(decoding: example, as: UTF8.self)
        XCTAssertEqual(agent.connectionState, .connecting)
        agent.connect()
        await Task.detached { fake.accept() }.value
        fake.say(state)
        await until { agent.connectionState == .connected }
        XCTAssertEqual(agent.connectionState, .connected)

        fake.leave()
        await until { agent.connectionState == .unreachable }
        XCTAssertEqual(agent.connectionState, .unreachable)

        agent.retry()
        XCTAssertEqual(agent.connectionState, .connecting)
        await Task.detached { fake.accept() }.value
        fake.say(state)
        await until { agent.connectionState == .connected }
        XCTAssertEqual(agent.connectionState, .connected)
        fake.leave()
    }

    func testStartStaysConnectingUntilTheAgentAppearsThenFallsBackAfterTimeout() async throws {
        let example = try XCTUnwrap(ProtocolTests.examples.first { $0.contains(Data(#""state""#.utf8)) })
        let state = String(decoding: example, as: UTF8.self)

        // When no agent comes up, stay in .connecting through the startup window, then fall back.
        let neverPath = NSTemporaryDirectory() + "dw-never-\(UUID().uuidString).sock"
        let never = Agent(path: neverPath)
        never.connect()
        await until { never.connectionState == .unreachable }

        var launched = 0
        let window = Duration.milliseconds(800)
        let began = ContinuousClock.now
        never.start(timeout: window, retryInterval: .milliseconds(40)) {
            launched += 1
        }
        XCTAssertEqual(launched, 1)
        XCTAssertEqual(never.connectionState, .connecting)
        for _ in 0..<8 {
            try await Task.sleep(for: .milliseconds(15))
            // A busy machine can sleep past the window.
            let shown = never.connectionState
            guard began.duration(to: .now) < window else { break }
            XCTAssertEqual(shown, .connecting,
                           "Start must not flash back to unreachable while the agent is still launching")
        }
        await until { never.connectionState == .unreachable }
        XCTAssertEqual(never.connectionState, .unreachable)

        // When the agent binds its socket mid-window, connect quickly without flipping to .unreachable,
        // and clear the startup grace window once connected.
        let delayedPath = NSTemporaryDirectory() + "dw-delayed-\(UUID().uuidString).sock"
        let delayed = Agent(path: delayedPath)
        delayed.connect()
        await until { delayed.connectionState == .unreachable }

        delayed.start(timeout: .seconds(4), retryInterval: .milliseconds(40)) {
            launched += 1
        }
        XCTAssertEqual(launched, 2)
        for _ in 0..<8 {
            try await Task.sleep(for: .milliseconds(15))
            XCTAssertEqual(delayed.connectionState, .connecting)
        }
        let fake = try FakeAgent(path: delayedPath)
        await Task.detached { fake.accept() }.value
        fake.say(state)
        await until { delayed.connectionState == .connected }
        XCTAssertEqual(delayed.connectionState, .connected)

        // A disconnect after connecting must go straight to .unreachable, not wait out the 4 s window.
        let beforeDisconnect = ContinuousClock.now
        fake.leave()
        await until { delayed.connectionState == .unreachable }
        XCTAssertEqual(delayed.connectionState, .unreachable)
        XCTAssertLessThan(beforeDisconnect.duration(to: ContinuousClock.now), .seconds(2))
    }
}
