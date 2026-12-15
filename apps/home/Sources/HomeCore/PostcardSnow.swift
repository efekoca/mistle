import CoreGraphics
import Foundation

// Only immutable copies of the parsed paths are shared by preview and export.
private struct Crystal: @unchecked Sendable {
    let path: CGPath
}

private struct CrystalArtwork {
    struct Mode: Decodable {
        let id: FlakeMode
        let minDepth, crystalShare, rareHeroShare: Double
        let crystalSizePt, rareHeroSizePt, crystalAlpha: SIMD2<Double>
    }

    private struct Manifest: Decodable {
        struct Presets: Decodable {
            let modes: [Mode]
            let sizeScales: [String: Double]
        }
        struct Flake: Decodable {
            let id: String
            let smallPool: Bool
        }
        let cell: Double
        let presets: Presets
        let flakes: [Flake]
    }

    let mode: Mode
    let scale: Double
    var all: [Crystal] = []
    var small: [Crystal] = []

    init(_ card: Postcard) throws {
        let missing = PostcardError.artwork("crystal")
        guard let json = HomeArtwork.url("flakes.json"), let svg = HomeArtwork.url("flakes.svg"),
              let manifest = try? JSONDecoder().decode(Manifest.self, from: Data(contentsOf: json)),
              let preset = manifest.presets.modes.first(where: { $0.id == card.mode }),
              let size = manifest.presets.sizeScales[card.size.rawValue],
              let document = try? XMLDocument(contentsOf: svg, options: .nodeLoadExternalEntitiesNever),
              let symbols = document.rootElement()?.elements(forName: "symbol"),
              symbols.count == manifest.flakes.count, manifest.cell > 0 else { throw missing }
        mode = preset
        scale = size
        for (symbol, flake) in zip(symbols, manifest.flakes) {
            guard symbol.attribute(forName: "id")?.stringValue == flake.id,
                  let data = symbol.elements(forName: "path").first?.attribute(forName: "d")?.stringValue,
                  let path = Self.path(data, cell: manifest.cell) else { throw missing }
            let crystal = Crystal(path: path)
            all.append(crystal)
            if flake.smallPool { small.append(crystal) }
        }
        guard !small.isEmpty else { throw missing }
    }

    // The atlas uses only closed M/L/Z polygons, including the cutouts.
    private static func path(_ data: String, cell: Double) -> CGPath? {
        let scanner = Scanner(string: data)
        let path = CGMutablePath()
        func point() -> CGPoint? {
            guard let x = scanner.scanDouble(), let y = scanner.scanDouble(),
                  (0...cell).contains(x), (0...cell).contains(y) else { return nil }
            return CGPoint(x: x / cell - 0.5, y: y / cell - 0.5)
        }
        while !scanner.isAtEnd {
            guard scanner.scanString("M") != nil, let start = point() else { return nil }
            path.move(to: start)
            while scanner.scanString("L") != nil {
                guard let next = point() else { return nil }
                path.addLine(to: next)
            }
            guard scanner.scanString("Z") != nil else { return nil }
            path.closeSubpath()
        }
        return path.boundingBoxOfPath.isEmpty ? nil : path.copy()
    }
}

struct PostcardSnow: Sendable {
    private struct Flake: Sendable {
        let x, start, depth, angle, size, alpha: Double
        let crystal: Crystal?
    }
    private var near: [Flake] = []
    private var far: [Flake] = []
    private let wind: Double

    init(_ card: Postcard) throws {
        let count = ["Very light": 90, "Light": 420, "Moderate": 850, "Heavy": 1650, "Very heavy": 3200]
        wind = ["Calm": 2, "Breeze": 9, "Windy": 30, "Blizzard": 80][card.wind] ?? 9
        let art = card.mode == .natural ? nil : try CrystalArtwork(card)
        var seed: UInt64 = 0x91c4_ea39
        func sample() -> Double {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return Double(seed >> 32) / 4294967296
        }
        for _ in 0..<(count[card.density] ?? 420) {
            let depth = sample(), roll = sample(), variant = sample()
            var size = (1.4 + 3.0 * depth) * (0.8 + 0.45 * variant)
            var alpha = 0.28 + 0.6 * depth
            var shape: Crystal?
            if let art, depth > art.mode.minDepth, roll < art.mode.crystalShare {
                let accent = depth > 0.86 && roll < art.mode.rareHeroShare
                let range = accent ? art.mode.rareHeroSizePt : art.mode.crystalSizePt
                size = (range.x + (range.y - range.x) * depth) * art.scale
                let opacity = art.mode.crystalAlpha
                alpha = opacity.x + (opacity.y - opacity.x) * depth
                let pool = accent || size >= 15.5 ? art.all : art.small
                shape = pool[Int(variant * Double(pool.count))]
            }
            let flake = Flake(x: sample() * 1320, start: sample(), depth: depth, angle: sample() * 2 * .pi,
                              size: size, alpha: alpha, crystal: shape)
            if depth > 0.9 { near.append(flake) } else { far.append(flake) }
        }
    }

    func draw(in context: CGContext, phase: Double, inFront: Bool) {
        let bounds = context.boundingBoxOfClipPath.insetBy(dx: -20, dy: -20)
        let turn = 2 * Double.pi * phase
        let laps = inFront ? 2.0 : 1.0
        context.setFillColor(CGColor.white)
        for flake in inFront ? near : far {
            // Both wraps happen outside the frame. Drift resets only between falls.
            let fall = flake.start + phase * laps
            let progress = fall - floor(fall)
            let swing = sin(turn + flake.angle)
            let sway = (4 + wind * 0.32) * swing + 3 * sin(2 * turn + flake.angle)
            let drift = wind * (0.45 + 0.55 * flake.depth) * Double(PostcardRenderer.duration) * progress / laps
            let horizontal = flake.x + drift + sway
            let x = horizontal - 1320 * floor(horizontal / 1320) - 20
            guard x >= bounds.minX, x <= bounds.maxX else { continue }
            let y = progress * 800 - 40 + 14 * sin(turn + 2 * flake.angle)
            let twinkle = 0.90 + 0.10 * sin(2 * turn + flake.angle)
            context.setAlpha(flake.alpha * twinkle)
            let size = flake.size
            if let path = flake.crystal?.path {
                context.saveGState()
                context.translateBy(x: x, y: y)
                context.rotate(by: flake.angle + 0.25 * swing)
                context.scaleBy(x: size, y: size)
                context.addPath(path)
                context.fillPath(using: .evenOdd)
                context.restoreGState()
            } else {
                context.fillEllipse(in: CGRect(x: x - size / 2, y: y - size / 2, width: size, height: size))
            }
        }
    }
}
