import CoreGraphics
import Foundation

enum PostcardBall {
    private static func smooth(_ x: Double) -> Double {
        let t = min(1, max(0, x))
        return t * t * (3 - 2 * t)
    }

    static func reliefScale(_ radius: Double) -> Double {
        let small = min(1, max(0, (30 - radius) / 22))
        return 1 + 2.25 * small * small * (1 - smooth((radius - 20) / 4))
    }

    // The same lattice and interpolation as noise_gradient in snow.wgsl.
    private static func pcg(_ value: UInt32) -> UInt32 {
        let s = value &* 747796405 &+ 2891336453
        let w = ((s >> ((s >> 28) + 4)) ^ s) &* 277803737
        return (w >> 22) ^ w
    }

    private static func noise(_ x: Double, _ y: Double) -> Double {
        let i = floor(x), j = floor(y)
        let u = smooth(x - i), v = smooth(y - j)
        func row(_ y: Double) -> Double {
            let hash = pcg(UInt32(y))
            let a = Double(pcg(UInt32(i) ^ hash))
            let b = Double(pcg(UInt32(i + 1) ^ hash))
            return a + (b - a) * u
        }
        return ((1 - v) * row(j) + v * row(j + 1)) / Double(UInt32.max) - 0.5
    }

    static func outline(radius: Double, index: Int, top: Bool) -> CGPath {
        let scale = reliefScale(radius)
        let seed = (radius * 0.037 + Double(index) * 0.618).truncatingRemainder(dividingBy: 1)
        let sx = 53.1 * seed + 7, sy = 97.7 * seed + 7
        let count = 128
        let points = (0..<count).map { i in
            let angle = Double(i) * 2 * .pi / Double(count)
            let x = cos(angle), y = sin(angle)
            let pack = noise(1.85 * x + sx, 1.85 * y + sy)
            let clump = noise(5 * x + sy, 5 * y + sx)
            var relief = (0.14 * pack + 0.035 * clump) * scale
            // Ease the lumps into the flat foot and the joins so small balls never separate.
            if index == 0 && y > 0 {
                let blend = max(0.04 - abs(x * x - 0.08), 0)
                let foot = min(x * x, 0.08) - blend * blend / 0.16
                relief += (foot - relief) * smooth((y - 0.55) / 0.45)
            } else if y > 0 || !top {
                relief *= smooth((1 - abs(y)) / 0.2)
            }
            let r = sqrt(1 + relief)
            return CGPoint(x: r * x, y: r * y)
        }
        func midpoint(_ a: CGPoint, _ b: CGPoint) -> CGPoint {
            CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
        }
        let path = CGMutablePath()
        path.move(to: midpoint(points[count - 1], points[0]))
        for i in points.indices {
            path.addQuadCurve(to: midpoint(points[i], points[(i + 1) % count]), control: points[i])
        }
        path.closeSubpath()
        return path
    }
}
