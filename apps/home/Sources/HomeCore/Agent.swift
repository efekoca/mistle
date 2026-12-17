// Home's link to the agent: it shows the last state the agent sent and sends it commands. Home keeps
// no settings of its own.

import AppKit
import Foundation
import Network
import Observation

@MainActor
@Observable
public final class Agent {
    public enum ConnectionState: Equatable, Sendable {
        case connecting
        case connected
        case unreachable
    }

    /// None until the agent answers, and again once it goes away.
    public private(set) var state: AgentState?
    public private(set) var incompatibleVersion: Int?
    public private(set) var connectionState: ConnectionState
    public var canRetry: Bool { !path.isEmpty }
    /// A menu edit or another client can retry the write at any time.
    public var problem: String? {
        guard let warning = state?.settingsError else { return commandError }
        guard let commandError, commandError != warning else { return warning }
        return "\(warning)\n\(commandError)"
    }
    private var commandError: String?
    var removal: RemovalFlow?

    @ObservationIgnored private let path: String
    @ObservationIgnored private var connection: NWConnection?
    @ObservationIgnored private var reconnectTask: Task<Void, Never>?
    @ObservationIgnored private var buffer = Data()
    private static let maxLine = 64 * 1024

    /// The socket beside the agent's settings file.
    public static var socketPath: String {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Mistle/agent.sock").path
    }

    public init(path: String = Agent.socketPath) {
        self.path = path
        self.connectionState = path.isEmpty ? .unreachable : .connecting
    }

    /// Shows `state` without an agent, as for pictures of the window.
    public init(showing state: AgentState) {
        self.path = ""
        self.state = state
        self.connectionState = .connected
    }

    /// Connects, and keeps reconnecting while the agent is away.
    public func connect() {
        guard !path.isEmpty, connection == nil else { return }
        reconnectTask?.cancel()
        reconnectTask = nil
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

    /// Retries right away and shows the connecting state until the attempt resolves.
    public func retry() {
        guard !path.isEmpty else { return }
        reconnectTask?.cancel()
        reconnectTask = nil
        connection?.cancel()
        connection = nil
        buffer.removeAll()
        connectionState = .connecting
        connect()
    }

    public func send(_ command: Command) {
        guard state != nil else { return }
        commandError = nil
        connection?.send(content: Wire.line(command), completion: .idempotent)
    }

    public func refreshLoginStatus() {
        // Earlier v3 agents do not understand refresh.
        guard state?.launchAtLoginRequiresApproval != nil else { return }
        connection?.send(content: Wire.line(.refresh), completion: .idempotent)
    }

    private func receive() {
        connection?.receive(minimumIncompleteLength: 1, maximumLength: Self.maxLine) {
            [weak self, weak connection] data, _, complete, error in
            MainActor.assumeIsolated {
                guard let self, let connection, self.connection === connection else { return }
                if let data, !self.read(data) { return self.drop() }
                if complete, error == nil, self.removal?.current == .quit, self.removal?.busy == true {
                    NSApplication.shared.terminate(nil)
                } else if complete || error != nil {
                    self.drop()
                } else {
                    self.receive()
                }
            }
        }
    }

    private func read(_ data: Data) -> Bool {
        buffer.append(data)
        while let end = buffer.firstIndex(of: 0x0A) {
            guard end - buffer.startIndex < Self.maxLine else { return false }
            let line = buffer[buffer.startIndex..<end]
            buffer.removeSubrange(buffer.startIndex...end)
            do {
                switch try Wire.decoder().decode(Message.self, from: line) {
                case .state(let state):
                    incompatibleVersion = nil
                    self.state = state
                    connectionState = .connected
                    removal?.receive(state)
                case .error(let message):
                    removal?.fail(message)
                    // The agent echoes save failures to the sender for older Home builds.
                    commandError = message == state?.settingsError || message == state?.objectsError ? nil : message
                }
            } catch let mismatch as IncompatibleVersion {
                // A peer cannot change versions mid-connection.
                if state == nil { incompatibleVersion = mismatch.version }
            } catch {
                continue
            }
        }
        return buffer.count < Self.maxLine
    }

    /// Forgets the agent, and looks for it again in a second.
    private func drop() {
        removal?.fail("Lost contact with Mistle. Retry after it reconnects.")
        connection?.cancel()
        connection = nil
        buffer.removeAll()
        state = nil
        incompatibleVersion = nil
        commandError = nil
        connectionState = .unreachable
        reconnectTask?.cancel()
        reconnectTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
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
