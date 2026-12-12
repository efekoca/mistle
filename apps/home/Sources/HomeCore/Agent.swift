// Home's link to the agent: it shows the last state the agent sent and sends it commands. Home keeps
// no settings of its own.

import AppKit
import Foundation
import Network
import Observation

@MainActor
@Observable
public final class Agent {
    /// None until the agent answers, and again once it goes away.
    public private(set) var state: AgentState?
    /// The agent's answer to the last command it could not act on.
    public private(set) var problem: String?

    @ObservationIgnored private let path: String
    @ObservationIgnored private var connection: NWConnection?
    @ObservationIgnored private var buffer = Data()

    /// The socket beside the agent's settings file.
    public static var socketPath: String {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Mistle/agent.sock").path
    }

    public init(path: String = Agent.socketPath) {
        self.path = path
    }

    /// Shows `state` without an agent, as for pictures of the window.
    public init(showing state: AgentState) {
        self.path = ""
        self.state = state
    }

    /// Connects, and keeps reconnecting while the agent is away.
    public func connect() {
        guard !path.isEmpty, connection == nil else { return }
        let connection = NWConnection(to: .unix(path: path), using: .tcp)
        self.connection = connection
        connection.stateUpdateHandler = { [weak self, weak connection] update in
            MainActor.assumeIsolated {
                // A connection given up on may still report.
                guard let self, let connection, self.connection === connection else { return }
                switch update {
                case .ready: self.receive()
                case .failed, .waiting: self.drop()
                default: break
                }
            }
        }
        connection.start(queue: .main)
    }

    public func send(_ command: Command) {
        connection?.send(content: Wire.line(command), completion: .idempotent)
    }

    private func receive() {
        connection?.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) {
            [weak self, weak connection] data, _, complete, error in
            MainActor.assumeIsolated {
                guard let self, let connection, self.connection === connection else { return }
                if let data { self.read(data) }
                if complete || error != nil { self.drop() } else { self.receive() }
            }
        }
    }

    private func read(_ data: Data) {
        buffer.append(data)
        while let end = buffer.firstIndex(of: 0x0A) {
            let line = buffer[buffer.startIndex..<end]
            buffer.removeSubrange(buffer.startIndex...end)
            switch try? Wire.decoder().decode(Message.self, from: line) {
            case .state(let state): self.state = state
            case .error(let message): problem = message
            case nil: break
            }
        }
    }

    /// Forgets the agent, and looks for it again in a second.
    private func drop() {
        connection?.cancel()
        connection = nil
        buffer.removeAll()
        state = nil
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(1))
            self?.connect()
        }
    }

    /// Starts the agent, whose bundle Home lives in.
    public static func launch() {
        let agent = Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
        guard agent.pathExtension == "app" else { return }
        NSWorkspace.shared.openApplication(at: agent, configuration: .init())
    }

    /// Whether Home sits inside the agent's bundle, so it can start it.
    public static var canLaunch: Bool {
        Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().pathExtension == "app"
    }
}
