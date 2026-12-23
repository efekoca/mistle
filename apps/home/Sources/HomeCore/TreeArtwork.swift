import ImageIO
import SwiftUI

enum HomeArtwork {
    static func url(_ name: String, in bundle: Bundle = .main) -> URL? {
        if let url = bundle.url(forResource: name, withExtension: nil) { return url }
        guard bundle.bundleURL.pathExtension.lowercased() != "app" else { return nil }
        return URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../../../assets/art/\(name)").standardized
    }

    static func atlas(_ name: String, width: Int, height: Int) -> CGImage? {
        guard let url = url(name), let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
              image.width == width, image.height == height,
              CGImageSourceGetStatusAtIndex(source, 0) == .statusComplete else { return nil }
        return image
    }
}

/// Coordinates in the original 130 × 200 tree, measured from the top left.
enum TreeArtwork {
    static let slots: [(CGFloat, CGFloat)] = [
        (53, 52), (75, 53), (42, 79), (66, 86), (87, 79),
        (34, 107.5), (62, 117), (94, 110), (26, 136), (67, 148),
        (96, 141), (37, 168), (93, 168),
    ]

    static let bulbs: [(CGFloat, CGFloat, Int)] = [
        (49, 20, 0), (61, 34.5, 1), (62.5, 54.5, 4), (48.5, 64, 3),
        (44, 75.5, 1), (63.5, 87.5, 0), (78, 93, 2), (77, 105, 1),
        (63.5, 112.5, 3), (38, 116, 2), (27.5, 122, 0), (29, 134, 1),
        (39.5, 141, 3), (52, 147.5, 4), (64, 151.5, 0), (77, 154, 2), (97, 154, 1),
    ]

    static let atlas = HomeArtwork.atlas("Tree.png", width: 1200, height: 732)

    private static func crop(_ x: Int, _ y: Int, _ w: Int, _ h: Int) -> CGImage? {
        atlas?.cropping(to: CGRect(x: x * 3, y: y * 3, width: w * 3, height: h * 3))
    }

    static let base = crop(1, 1, 130, 200)
    static let snowyBase = crop(133, 1, 130, 200)
    static let gifts = crop(265, 163, 130, 40)
    private static let giftImages: [TreeGifts.Style: CGImage] = {
        guard let atlas = HomeArtwork.atlas("Gifts.png", width: 324, height: 132) else { return [:] }
        var images: [TreeGifts.Style: CGImage] = [:]
        for style in TreeGifts.Style.allCases {
            images[style] = atlas.cropping(to: style.tile.applying(.init(scaleX: 3, y: 3)))
        }
        return images
    }()

    static func gift(_ style: TreeGifts.Style) -> CGImage? { giftImages[style] }

    static let wire = crop(265, 1, 130, 160)
    static let star = crop(200, 204, 22, 22)
    static let ornaments = (0..<12).map { crop(1 + 16 * $0, 204, 14, 17) }
    static let smallOrnaments = (0..<12).map { crop(193 + 16 * $0, 225, 14, 17) }
    static func ornament(_ id: Int, at slot: Int) -> CGImage? {
        switch slot {
        case 0, 1, 4, 5, 7, 11: smallOrnaments[id - 1]
        default: ornaments[id - 1]
        }
    }
    static let foregroundBranches = slots.indices.map { i in
        crop(230 + 16 * (i % 7), 204 + 10 * (i / 7), 14, 8)
    }
    static let lights = (0..<5).map { crop(101 + 18 * $0, 225, 16, 16) }

    /// Half the width of the light a bulb throws on the branches, in points.
    private static let reach: CGFloat = 24
    /// That light, as `tree.wgsl` draws it around a fully lit bulb of each colour.
    private static let thrown: [CGImage?] = [0xFFC368, 0xF43D63, 0x5479FA, 0xF4BB60, 0x79F4CE].map { rgb in
        let side = Int(reach * 6)
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let steps = (0...24).map { CGFloat($0) / 24 }
        let colors = steps.map { d in
            let near = 1 - d * d
            return Color(rgb: rgb).opacity(0.62 * near * near / (1 + 8 * d * d)).cgColor
        }
        guard let gradient = CGGradient(colorsSpace: space, colors: colors.compactMap { $0 } as CFArray, locations: steps) else { return nil }
        let center = CGPoint(x: side / 2, y: side / 2)
        context.drawRadialGradient(gradient, startCenter: center, startRadius: 0,
                                   endCenter: center, endRadius: CGFloat(side / 2), options: [])
        return context.makeImage()
    }

    static func draw(_ tree: TreeDesign, gifts layout: TreeGifts?,
                     using draw: (CGImage?, CGFloat, CGFloat) throws -> Void) rethrows {
        try draw(tree.snow ? snowyBase : base, 0, 0)
        guard !tree.plain else { return }
        if let layout, layout != TreeGifts() {
            if layout.enabled {
                for box in layout.items {
                    try draw(gift(box.style), box.frame.minX, box.frame.minY)
                }
            }
        } else {
            // Keep the original rasterization for older agents and the classic layout.
            try draw(gifts, 0, 160)
        }
        if tree.lights != .off {
            try draw(wire, 0, 0)
            let bulbs = bulbs.map { ($0, $1, tree.lights == .warm ? 0 : $2) }
            for (x, y, color) in bulbs { try draw(thrown[color], x + 8 - reach, y + 8.5 - reach) }
            for (x, y, color) in bulbs { try draw(lights[color], x, y) }
        }
        for (i, (id, (x, y))) in zip(tree.ornaments, slots).enumerated() where id != 0 {
            try draw(ornament(id, at: i), x - 7, y - 10)
            try draw(foregroundBranches[i], x - 7, y - 10)
        }
        if tree.star { try draw(star, 54, -19) }
    }
}

struct TreePicture: View {
    let tree: TreeDesign
    var gifts: TreeGifts?
    let scale: CGFloat

    var body: some View {
        let width = tree.plain ? 130 : (gifts?.width ?? 130)
        Canvas { context, _ in
            context.scaleBy(x: scale, y: scale)
            context.translateBy(x: (width - 130) / 2, y: 19)
            TreeArtwork.draw(tree, gifts: gifts) { image, x, y in
                guard let image else { return }
                context.draw(Image(decorative: image, scale: 3), at: CGPoint(x: x, y: y), anchor: .topLeading)
            }
        }
        .frame(width: width * scale, height: 219 * scale)
        .frame(width: 130 * scale)
        .accessibilityHidden(true)
    }
}

struct WinterSky: View {
    var body: some View {
        Canvas { context, size in
            let center = CGPoint(x: size.width * 0.5, y: size.height * 0.48)
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                Gradient(colors: [Color(red: 0.17, green: 0.41, blue: 0.51),
                                  Color(red: 0.045, green: 0.09, blue: 0.19)]),
                center: center, startRadius: 0, endRadius: size.height * 0.61))
            for i in 1...Int(max(1, size.height / 4)) {
                let r = CGFloat(i % 4 + 2) * 0.45
                let x = CGFloat(i * i * 37 % 997) / 997 * size.width
                let y = CGFloat(i * 79 % 101) / 101 * size.height
                context.fill(Path(ellipseIn: CGRect(x: x, y: y, width: r, height: r)),
                             with: .color(.white.opacity(Double(i % 5 + 1) * 0.1)))
            }
        }
        .accessibilityHidden(true)
    }
}
