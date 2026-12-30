import Foundation

public struct TreeDesign: Codable, Equatable, Sendable {
    public enum Lights: String, Codable, CaseIterable, Sendable {
        case off, warm, color

        var title: String {
            switch self {
            case .off: tr("Off")
            case .warm: tr("Warm")
            case .color: tr("Color")
            }
        }
    }

    /// What the string of lights does, like the button on a real one.
    public enum LightMode: String, Codable, CaseIterable, Sendable {
        case steady, twinkle, fade, chase, mix

        var title: String {
            switch self {
            case .steady: tr("Steady")
            case .twinkle: tr("Twinkle")
            case .fade: tr("Fade")
            case .chase: tr("Chase")
            case .mix: tr("Mix")
            }
        }
    }

    public var enabled = false
    public var snow = true
    public var star = true
    public var lights = Lights.warm
    public var lightMode = LightMode.twinkle
    public private(set) var ornaments = Array(repeating: 0, count: 13)
    /// Hides ornaments, star, lights and gifts while keeping their layout.
    public var plain = false

    private enum CodingKeys: String, CodingKey {
        case enabled, snow, star, lights, lightMode, ornaments, plain
    }

    public init() {}

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try c.decode(Bool.self, forKey: .enabled)
        snow = try c.decode(Bool.self, forKey: .snow)
        star = try c.decode(Bool.self, forKey: .star)
        lights = try c.decode(Lights.self, forKey: .lights)
        lightMode = try c.decodeIfPresent(LightMode.self, forKey: .lightMode) ?? .twinkle
        let ids = try c.decode([Int].self, forKey: .ornaments)
        guard ids.count == ornaments.count, ids.allSatisfy({ (0...12).contains($0) }) else {
            throw DecodingError.dataCorruptedError(
                forKey: .ornaments, in: c, debugDescription: "Expected 13 ornament IDs from 0 through 12")
        }
        ornaments = ids
        plain = try c.decodeIfPresent(Bool.self, forKey: .plain) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(enabled, forKey: .enabled)
        try c.encode(snow, forKey: .snow)
        try c.encode(star, forKey: .star)
        try c.encode(lights, forKey: .lights)
        try c.encode(lightMode, forKey: .lightMode)
        try c.encode(ornaments, forKey: .ornaments)
        if plain { try c.encode(plain, forKey: .plain) }
    }

    mutating func place(_ id: Int, at slot: Int) {
        guard ornaments.indices.contains(slot), (0...12).contains(id) else { return }
        ornaments[slot] = id
    }

    mutating func clear() {
        ornaments = Array(repeating: 0, count: ornaments.count)
    }

    // These are starting points for the editor. The wire format only carries
    // the resulting slots, so a saved arrangement remains individually editable.
    enum Arrangement: String, CaseIterable {
        case mine = "Mine", hearth = "Hearth", frost = "Frost", candlelight = "Candlelight"

        var title: String {
            switch self {
            case .mine: tr("Mine")
            case .hearth: tr("Hearth")
            case .frost: tr("Frost")
            case .candlelight: tr("Candlelight")
            }
        }
    }

    struct Layouts {
        private(set) var selection = Arrangement.mine
        private var slots: [Arrangement: [Int]] = [
            .hearth: [1, 0, 0, 7, 1, 3, 9, 0, 0, 0, 7, 1, 11],
            .frost: [0, 4, 2, 0, 8, 0, 12, 2, 6, 4, 0, 0, 10],
            .candlelight: [0, 0, 0, 4, 0, 7, 0, 11, 0, 3, 0, 12, 0],
        ]

        mutating func select(_ choice: Arrangement, in draft: inout TreeDesign) {
            slots[selection] = draft.ornaments
            if let next = slots[choice] {
                selection = choice
                draft.ornaments = next
            }
        }
    }
}
