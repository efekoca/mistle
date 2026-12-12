// What Home and the agent say to each other: one JSON object a line, its kind in `type`. The agent
// defines it (crates/effects-core/src/ipc.rs); both sides test against crates/effects-core/protocol.jsonl.

import Foundation

public let protocolVersion = 2

/// Home to the agent. Each sets a value rather than toggling one.
public enum Command: Codable, Equatable, Sendable {
    case setDensity(String)
    case setWind(String)
    case setPaused(Bool)
    case setDockSupport(Bool)
    case setKeepWindowsClean(Bool)
    case setScreen(key: String, on: Bool)
    /// Puts the winter wallpaper on every screen, or what they showed before back.
    case setWallpaper(Bool)
    /// Shows presets on screen without saving them, until `endPreview` or Home leaves.
    case preview(density: String?, wind: String?)
    case endPreview

    private enum Key: String, CodingKey {
        case type, name, paused, on, key, density, wind
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .type) {
        case "set_density": self = .setDensity(try c.decode(String.self, forKey: .name))
        case "set_wind": self = .setWind(try c.decode(String.self, forKey: .name))
        case "set_paused": self = .setPaused(try c.decode(Bool.self, forKey: .paused))
        case "set_dock_support": self = .setDockSupport(try c.decode(Bool.self, forKey: .on))
        case "set_keep_windows_clean": self = .setKeepWindowsClean(try c.decode(Bool.self, forKey: .on))
        case "set_screen":
            self = .setScreen(key: try c.decode(String.self, forKey: .key), on: try c.decode(Bool.self, forKey: .on))
        case "set_wallpaper": self = .setWallpaper(try c.decode(Bool.self, forKey: .on))
        case "preview":
            self = .preview(
                density: try c.decodeIfPresent(String.self, forKey: .density),
                wind: try c.decodeIfPresent(String.self, forKey: .wind))
        case "end_preview": self = .endPreview
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "unknown command \(other)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .setDensity(let name):
            try c.encode("set_density", forKey: .type)
            try c.encode(name, forKey: .name)
        case .setWind(let name):
            try c.encode("set_wind", forKey: .type)
            try c.encode(name, forKey: .name)
        case .setPaused(let paused):
            try c.encode("set_paused", forKey: .type)
            try c.encode(paused, forKey: .paused)
        case .setDockSupport(let on):
            try c.encode("set_dock_support", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setKeepWindowsClean(let on):
            try c.encode("set_keep_windows_clean", forKey: .type)
            try c.encode(on, forKey: .on)
        case .setScreen(let key, let on):
            try c.encode("set_screen", forKey: .type)
            try c.encode(key, forKey: .key)
            try c.encode(on, forKey: .on)
        case .setWallpaper(let on):
            try c.encode("set_wallpaper", forKey: .type)
            try c.encode(on, forKey: .on)
        case .preview(let density, let wind):
            try c.encode("preview", forKey: .type)
            try c.encodeIfPresent(density, forKey: .density)
            try c.encodeIfPresent(wind, forKey: .wind)
        case .endPreview:
            try c.encode("end_preview", forKey: .type)
        }
    }
}

/// How things stand in the agent; it sends this on connecting and after every change.
public struct AgentState: Codable, Equatable, Sendable {
    public var version: Int
    /// Preset names, lightest and calmest first.
    public var densities: [String]
    public var winds: [String]
    /// The saved choices, whatever a preview shows.
    public var density: String
    public var wind: String
    public var paused: Bool
    /// The menu's status line.
    public var status: String
    public var dockSupport: DockSupport
    public var keepWindowsClean: Bool
    public var screens: [Screen]
    public var previewing: Bool
    public var wallpaper: Bool
    /// This build has wallpapers to put on.
    public var wallpaperAvailable: Bool

    public init(
        version: Int = protocolVersion, densities: [String], winds: [String], density: String, wind: String,
        paused: Bool, status: String, dockSupport: DockSupport, keepWindowsClean: Bool, screens: [Screen],
        previewing: Bool, wallpaper: Bool, wallpaperAvailable: Bool
    ) {
        self.version = version
        self.densities = densities
        self.winds = winds
        self.density = density
        self.wind = wind
        self.paused = paused
        self.status = status
        self.dockSupport = dockSupport
        self.keepWindowsClean = keepWindowsClean
        self.screens = screens
        self.previewing = previewing
        self.wallpaper = wallpaper
        self.wallpaperAvailable = wallpaperAvailable
    }
}

public enum DockSupport: String, Codable, Sendable {
    case off
    /// On, without Accessibility: the Dock's place is estimated.
    case estimated
    case exact
}

public struct Screen: Codable, Equatable, Identifiable, Sendable {
    /// Stays the same across replugging and launches.
    public var key: String
    public var name: String
    public var on: Bool
    public var id: String { key }

    public init(key: String, name: String, on: Bool) {
        self.key = key
        self.name = name
        self.on = on
    }
}

/// The agent to Home.
public enum Message: Codable, Equatable, Sendable {
    case state(AgentState)
    /// A line the agent could not act on.
    case error(String)

    private enum Key: String, CodingKey {
        case type, message
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .type) {
        case "state": self = .state(try AgentState(from: decoder))
        case "error": self = .error(try c.decode(String.self, forKey: .message))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: c, debugDescription: "unknown message \(other)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .state(let state):
            try c.encode("state", forKey: .type)
            try state.encode(to: encoder)
        case .error(let message):
            try c.encode("error", forKey: .type)
            try c.encode(message, forKey: .message)
        }
    }
}

public enum Wire {
    public static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }

    public static func encoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }

    /// A command as a line.
    public static func line(_ command: Command) -> Data {
        var data = (try? encoder().encode(command)) ?? Data()
        data.append(0x0A)
        return data
    }
}
