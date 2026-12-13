import Foundation

public struct TreeDesign: Codable, Equatable, Sendable {
    public enum Lights: String, Codable, CaseIterable, Sendable {
        case off, warm, color
    }

    public var enabled = false
    public var snow = true
    public var star = true
    public var lights = Lights.warm
    public private(set) var ornaments = Array(repeating: 0, count: 13)

    public init() {}

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try c.decode(Bool.self, forKey: .enabled)
        snow = try c.decode(Bool.self, forKey: .snow)
        star = try c.decode(Bool.self, forKey: .star)
        lights = try c.decode(Lights.self, forKey: .lights)
        let ids = try c.decode([Int].self, forKey: .ornaments)
        guard ids.count == ornaments.count, ids.allSatisfy({ (0...12).contains($0) }) else {
            throw DecodingError.dataCorruptedError(
                forKey: .ornaments, in: c, debugDescription: "Expected 13 ornament IDs from 0 through 12")
        }
        ornaments = ids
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
