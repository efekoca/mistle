import SwiftUI

/// Eolin's approved 18 × 18 pt menu bar silhouette (awake or sleeping eyes).
struct EolinGlyph: Shape {
    var sleeping = false

    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 18
        let sy = rect.height / 18
        let ox = rect.minX
        let oy = rect.minY
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: ox + x * sx, y: oy + y * sy)
        }

        var path = Path()
        // Dome
        path.move(to: p(2.55, 7.9))
        path.addCurve(to: p(8.75, 2), control1: p(2.55, 4.45), control2: p(5.1, 2))
        path.addCurve(to: p(14.9, 7.6), control1: p(12.4, 2), control2: p(14.9, 4.55))
        path.addCurve(to: p(14.1, 8.65), control1: p(14.9, 8.15), control2: p(14.6, 8.5))
        path.addCurve(to: p(3.4, 8.75), control1: p(11.6, 9.2), control2: p(6.05, 9.3))
        path.addCurve(to: p(2.55, 7.9), control1: p(2.85, 8.6), control2: p(2.55, 8.3))
        path.closeSubpath()

        // Scarf
        path.move(to: p(2.85, 10.15))
        path.addCurve(to: p(14.55, 9.85), control1: p(5.95, 10.8), control2: p(11.55, 10.65))
        path.addCurve(to: p(14.95, 12.65), control1: p(16.05, 9.45), control2: p(16.4, 11.95))
        path.addCurve(to: p(14.75, 13.75), control1: p(14.35, 12.95), control2: p(14.3, 13.2))
        path.addCurve(to: p(15.38, 14.95), control1: p(15.1, 14.18), control2: p(15.3, 14.55))
        path.addCurve(to: p(14.25, 16), control1: p(15.5, 15.55), control2: p(15, 16))
        path.addLine(to: p(12.2, 16))
        path.addCurve(to: p(10.8, 15.05), control1: p(11.5, 16), control2: p(11.1, 15.65))
        path.addCurve(to: p(9.5, 13.55), control1: p(10.45, 14.4), control2: p(10, 13.95))
        path.addCurve(to: p(2.55, 12.85), control1: p(6.95, 13.7), control2: p(4.25, 13.45))
        path.addCurve(to: p(2.85, 10.15), control1: p(1.2, 12.3), control2: p(1.45, 9.85))
        path.closeSubpath()

        if sleeping {
            // Left sleeping eye
            path.move(to: p(6.91, 5.88))
            path.addCurve(to: p(6.06, 6.22), control1: p(6.58, 5.74), control2: p(6.2, 5.89))
            path.addCurve(to: p(6.4, 7.08), control1: p(5.92, 6.55), control2: p(6.07, 6.93))
            path.addCurve(to: p(8.59, 6.88), control1: p(7.11, 7.39), control2: p(7.94, 7.31))
            path.addCurve(to: p(8.77, 5.98), control1: p(8.89, 6.69), control2: p(8.97, 6.28))
            path.addCurve(to: p(7.87, 5.8), control1: p(8.57, 5.68), control2: p(8.17, 5.6))
            path.addCurve(to: p(6.91, 5.88), control1: p(7.59, 5.99), control2: p(7.23, 6.02))
            path.closeSubpath()

            // Right sleeping eye
            path.move(to: p(11.11, 5.63))
            path.addCurve(to: p(10.26, 5.97), control1: p(10.78, 5.49), control2: p(10.4, 5.64))
            path.addCurve(to: p(10.6, 6.83), control1: p(10.12, 6.3), control2: p(10.27, 6.68))
            path.addCurve(to: p(12.79, 6.63), control1: p(11.31, 7.14), control2: p(12.14, 7.06))
            path.addCurve(to: p(12.97, 5.73), control1: p(13.09, 6.44), control2: p(13.17, 6.03))
            path.addCurve(to: p(12.07, 5.55), control1: p(12.77, 5.43), control2: p(12.37, 5.35))
            path.addCurve(to: p(11.11, 5.63), control1: p(11.79, 5.74), control2: p(11.43, 5.77))
            path.closeSubpath()
        } else {
            // Left open eye
            path.move(to: p(7.45, 4.93))
            path.addCurve(to: p(6.45, 6.25), control1: p(6.9, 4.93), control2: p(6.45, 5.52))
            path.addCurve(to: p(7.45, 7.57), control1: p(6.45, 6.98), control2: p(6.9, 7.57))
            path.addCurve(to: p(8.45, 6.25), control1: p(8, 7.57), control2: p(8.45, 6.98))
            path.addCurve(to: p(7.45, 4.93), control1: p(8.45, 5.52), control2: p(8, 4.93))
            path.closeSubpath()

            // Right open eye
            path.move(to: p(11.65, 4.53))
            path.addCurve(to: p(10.65, 5.85), control1: p(11.1, 4.53), control2: p(10.65, 5.12))
            path.addCurve(to: p(11.65, 7.17), control1: p(10.65, 6.58), control2: p(11.1, 7.17))
            path.addCurve(to: p(12.65, 5.85), control1: p(12.2, 7.17), control2: p(12.65, 6.58))
            path.addCurve(to: p(11.65, 4.53), control1: p(12.65, 5.12), control2: p(12.2, 4.53))
            path.closeSubpath()
        }
        return path
    }
}

struct EolinIcon: View {
    var sleeping = false
    var size: CGFloat = 24

    var body: some View {
        EolinGlyph(sleeping: sleeping)
            .fill(style: FillStyle(eoFill: true))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Simple vector icon of two stacked snowballs for the first-run tour.
struct SnowballStackIcon: View {
    var size: CGFloat = 24

    var body: some View {
        Canvas { context, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 24
            func circle(cx: CGFloat, cy: CGFloat, r: CGFloat) -> Path {
                Path(ellipseIn: CGRect(x: (cx - r) * s, y: (cy - r) * s, width: r * 2 * s, height: r * 2 * s))
            }
            let body = Path { p in
                p.addPath(circle(cx: 12, cy: 16.0, r: 7.0))
                p.addPath(circle(cx: 12, cy: 6.9, r: 4.7))
            }
            context.fill(body, with: .style(.tint))
            let eyeLeft = circle(cx: 10.4, cy: 6.4, r: 0.85)
            let eyeRight = circle(cx: 13.6, cy: 6.4, r: 0.85)
            context.blendMode = .destinationOut
            context.fill(eyeLeft, with: .color(.black))
            context.fill(eyeRight, with: .color(.black))
        }
        .compositingGroup()
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Simple vector lantern icon for Hesper & the snowplow in the first-run tour.
struct LanternIcon: View {
    var size: CGFloat = 24

    var body: some View {
        Canvas { context, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 24
            // Handle ring
            let ring = Path(ellipseIn: CGRect(x: 9.5 * s, y: 2.4 * s, width: 5 * s, height: 3.6 * s))
            context.stroke(ring, with: .style(.tint), lineWidth: 1.6 * s)
            // Cap
            let cap = Path(roundedRect: CGRect(x: 7.5 * s, y: 5.5 * s, width: 9 * s, height: 2.3 * s), cornerRadius: 1.1 * s)
            context.fill(cap, with: .style(.tint))
            // Glass frame
            let glass = Path(roundedRect: CGRect(x: 6.8 * s, y: 7.6 * s, width: 10.4 * s, height: 11.2 * s), cornerRadius: 2.2 * s)
            context.stroke(glass, with: .style(.tint), lineWidth: 1.8 * s)
            // Warm flame/glow center
            let flame = Path(ellipseIn: CGRect(x: 10.1 * s, y: 10.8 * s, width: 3.8 * s, height: 4.8 * s))
            context.fill(flame, with: .style(.tint))
            // Base
            let base = Path(roundedRect: CGRect(x: 6.2 * s, y: 19 * s, width: 11.6 * s, height: 2.4 * s), cornerRadius: 1.2 * s)
            context.fill(base, with: .style(.tint))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
