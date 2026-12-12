import Foundation
import XCTest

@testable import HomeCore

/// A stand-in for the agent: one Unix socket, one client at a time.
final class FakeAgent: @unchecked Sendable {
    let path: String
    private let listener: Int32
    private var client: Int32 = -1

    init() throws {
        path = NSTemporaryDirectory() + "dw-home-\(getpid()).sock"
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
        client = Darwin.accept(listener, nil, nil)
        var timeout = timeval(tv_sec: 2, tv_usec: 0)
        setsockopt(client, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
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
    func until(_ done: @escaping () -> Bool) async {
        for _ in 0..<200 where !done() {
            try? await Task.sleep(for: .milliseconds(10))
        }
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

        agent.send(.setWind("Calm"))
        let heard = await Task.detached { fake.hear() }.value
        let command = try Wire.decoder().decode(Command.self, from: Data(heard.utf8))
        XCTAssertEqual(command, .setWind("Calm"))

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
}
