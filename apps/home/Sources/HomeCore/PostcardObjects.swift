import CoreGraphics
import Foundation

private func gradient(_ colors: CGColor...) -> CGGradient {
    CGGradient(colorsSpace: PostcardRenderer.space, colors: colors as CFArray, locations: nil)!
}

extension CGContext {
    func paint(_ image: CGImage, in rect: CGRect) {
        saveGState()
        translateBy(x: rect.minX, y: rect.maxY)
        scaleBy(x: 1, y: -1)
        draw(image, in: CGRect(origin: .zero, size: rect.size))
        restoreGState()
    }

    func drawGround(night: Bool) {
        let crest = night ? CGColor(red: 0.78, green: 0.91, blue: 1, alpha: 1) : .white
        let ice = night ? CGColor(red: 0.39, green: 0.57, blue: 0.79, alpha: 1)
                        : CGColor(red: 0.72, green: 0.84, blue: 0.96, alpha: 1)
        func drift(_ left: CGFloat, _ middle: CGFloat, _ right: CGFloat, shade: CGGradient) {
            saveGState()
            move(to: CGPoint(x: 0, y: left))
            addCurve(to: CGPoint(x: 640, y: middle), control1: CGPoint(x: 260, y: left - 15),
                     control2: CGPoint(x: 440, y: middle))
            addCurve(to: CGPoint(x: 1280, y: right), control1: CGPoint(x: 930, y: middle),
                     control2: CGPoint(x: 1070, y: right - 14))
            addLine(to: CGPoint(x: 1280, y: 720))
            addLine(to: CGPoint(x: 0, y: 720))
            clip()
            drawLinearGradient(shade, start: CGPoint(x: 640, y: middle - 8), end: CGPoint(x: 640, y: 733),
                               options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
            restoreGState()
        }
        drift(614, 625, 594, shade: gradient(crest, ice, ice))
        drift(662, 642, 678, shade: gradient(crest, ice))
    }

    func shadow(x: CGFloat, y: CGFloat, radius: CGFloat) {
        saveGState()
        translateBy(x: x, y: y)
        scaleBy(x: 1, y: 0.14)
        let blue = CGColor(red: 0.09, green: 0.22, blue: 0.44, alpha: 0.60)
        drawRadialGradient(gradient(blue, blue.copy(alpha: 0)!), startCenter: .zero, startRadius: 0,
                           endCenter: .zero, endRadius: radius * 1.4, options: [])
        restoreGState()
    }

    fileprivate func ball(x: CGFloat, y: CGFloat, radius r: CGFloat, outline: CGPath) {
        saveGState()
        translateBy(x: x, y: y)
        scaleBy(x: r, y: r)
        addPath(outline)
        clip()
        let shade = gradient(.white, CGColor(red: 0.95, green: 0.98, blue: 1, alpha: 1),
                             CGColor(red: 0.73, green: 0.84, blue: 0.96, alpha: 1),
                             CGColor(red: 0.52, green: 0.67, blue: 0.85, alpha: 1))
        drawRadialGradient(shade, startCenter: CGPoint(x: -0.38, y: -0.5), startRadius: 0.1,
                           endCenter: .zero, endRadius: 1.07, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        restoreGState()
    }
}

extension PostcardScene {
    func drawStack(in context: CGContext, x: CGFloat, ground: CGFloat) throws {
        try Self.drawStack(in: context, x: x, ground: ground, radii: card.balls, style: card.style, outfit: outfit)
    }

    static func drawStack(in context: CGContext, x: CGFloat, ground: CGFloat, radii: [Double],
                          style: SnowmanStyle, outfit: CGImage?) throws {
        let height = radii.reduce(0, +) * 2 + (outfit == nil ? 0 : radii.last!)
        let scale = min((radii.count == 3 ? 228 : 184) / height, 68 / radii.max()!)
        let balls = radii.map { $0 * scale }
        var y = ground - balls[0]
        context.shadow(x: x, y: ground - 2, radius: balls[0])
        var bodyY = y
        for (index, radius) in balls.enumerated() {
            if index > 0 {
                let lower = balls[index - 1]
                bodyY = y
                y -= lower + radius - 0.15 * min(lower, radius)
                context.shadow(x: x, y: y + radius, radius: min(lower, radius) * 0.62)
            }
            let outline = PostcardBall.outline(radius: radii[index], index: index, top: index == balls.count - 1)
            context.ball(x: x, y: y, radius: radius, outline: outline)
        }
        guard let outfit else { return }

        // The 6× sheet and neck chord share the agent's placement.json anchors.
        let h = balls.last!, b = balls[balls.count - 2]
        func part(_ tile: CGRect, anchor: CGPoint, at point: CGPoint, tilt: CGFloat = 0,
                  sx: CGFloat? = nil, sy: CGFloat? = nil) throws {
            guard let image = outfit.cropping(to: tile.applying(.init(scaleX: 6, y: 6)))
            else { throw PostcardError.artwork("character") }
            context.saveGState()
            context.translateBy(x: point.x, y: point.y)
            context.rotate(by: tilt * .pi / 180)
            context.scaleBy(x: sx ?? h / 20, y: sy ?? h / 20)
            context.paint(image, in: CGRect(x: -anchor.x, y: -anchor.y, width: tile.width, height: tile.height))
            context.restoreGState()
        }
        func coal(_ tileX: CGFloat, _ cx: CGFloat, _ cy: CGFloat, _ radius: CGFloat) throws {
            try part(CGRect(x: tileX, y: 84, width: 5, height: 5), anchor: CGPoint(x: 2.5, y: 2.5),
                     at: CGPoint(x: cx, y: cy), sx: radius / 20, sy: radius / 20)
        }
        try coal(36, x, bodyY - 0.35 * b, b)
        try coal(4, x, bodyY + 0.05 * b, b)
        try coal(20, x, bodyY + 0.45 * b, b)
        let blue = style == .beanie
        let d = bodyY - y
        let neck = (d * d + h * h - b * b) / (2 * d)
        let halfWidth = sqrt(max(0, h * h - neck * neck))
        try part(CGRect(x: blue ? 76 : 4, y: 44, width: 27.5, height: 29), anchor: CGPoint(x: 10, y: 5),
                 at: CGPoint(x: x, y: y + neck), sx: halfWidth / 8)
        try coal(4, x - 0.30 * h, y - 0.10 * h, h)
        try coal(20, x + 0.40 * h, y - 0.10 * h, h)
        try part(CGRect(x: 68, y: 84, width: 12, height: 5), anchor: CGPoint(x: 1, y: 2.5),
                 at: CGPoint(x: x, y: y + 0.20 * h), tilt: 16)
        let hat = CGPoint(x: x, y: y - 0.60 * h)
        if blue {
            try part(CGRect(x: 60, y: 4, width: 36, height: 31.5), anchor: CGPoint(x: 18, y: 28), at: hat, tilt: 3)
        } else {
            try part(CGRect(x: 4, y: 4, width: 48, height: 30), anchor: CGPoint(x: 24, y: 27), at: hat, tilt: -7)
        }
    }
}
