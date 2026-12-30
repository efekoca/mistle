import Foundation

public struct TreeGifts: Codable, Equatable, Sendable {
    enum Style: Int, Codable, CaseIterable, Sendable {
        case ruby = 1, sapphire, mint

        var shortName: String {
            switch self {
            case .ruby: tr("Ruby")
            case .sapphire: tr("Sapphire")
            case .mint: tr("Mint")
            }
        }

        var name: String {
            switch self {
            case .ruby: tr("Ruby & Gold")
            case .sapphire: tr("Sapphire & Mint")
            case .mint: tr("Mint & Ruby")
            }
        }

        var tile: CGRect {
            switch self {
            case .ruby: CGRect(x: 1, y: 8, width: 34, height: 34)
            case .sapphire: CGRect(x: 37, y: 2, width: 28, height: 40)
            case .mint: CGRect(x: 67, y: 12, width: 40, height: 30)
            }
        }
    }

    struct Gift: Codable, Equatable, Sendable {
        var style: Style
        var x: CGFloat

        var frame: CGRect {
            let size = style.tile.size
            return CGRect(x: x - size.width / 2, y: 200 - size.height, width: size.width, height: size.height)
        }

        var percent: Int {
            Int(((x - range.lowerBound) / (range.upperBound - range.lowerBound) * 100).rounded())
        }
    }

    static let limit = 6
    static let range: ClosedRange<CGFloat> = -12...142
    var enabled = true
    var items: [Gift] = [
        Gift(style: .sapphire, x: 16), Gift(style: .mint, x: 34), Gift(style: .ruby, x: 112),
    ]

    init() {}

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try c.decode(Bool.self, forKey: .enabled)
        items = try c.decode([Gift].self, forKey: .items)
        guard items.count <= Self.limit, items.allSatisfy({ Self.range.contains($0.x) }) else {
            throw DecodingError.dataCorruptedError(forKey: .items, in: c, debugDescription: "Invalid tree gifts")
        }
    }

    var width: CGFloat {
        guard enabled else { return 130 }
        return items.reduce(130) { width, gift in
            max(width, 2 * abs(gift.x - 65) + gift.frame.width)
        }
    }
}
