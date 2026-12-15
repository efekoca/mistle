// The bottom 216 points of a 1512 x 982 pt Retina screen. A plain translucent
// shelf stands in for the Dock so no personal icons or windows are recorded.
import CoreGraphics
import Foundation
import ImageIO

let args = CommandLine.arguments
let file = URL(fileURLWithPath: args[1]) as CFURL
let source = CGImageSourceCreateWithURL(file, nil)!
let night = CGImageSourceCreateImageAtIndex(source, 3, nil)!
let p3 = CGColorSpace(name: CGColorSpace.displayP3)!
let context = CGContext(
    data: nil, width: 3024, height: 432, bitsPerComponent: 8,
    bytesPerRow: 0, space: p3, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
context.scaleBy(x: 2, y: 2)
context.interpolationQuality = .high
let width = CGFloat(night.width) * 982 / CGFloat(night.height)
context.draw(night, in: CGRect(x: (1512 - width) / 2, y: 0, width: width, height: 982))
if ProcessInfo.processInfo.environment["MISTLE_DOCK_WINDOW"] != nil {
    // The matching window in the Metal pass ends 2 pt above the glass.
    context.setFillColor(CGColor(gray: 0.21, alpha: 1))
    context.fill(CGRect(x: 0, y: 87, width: 1512, height: 129))
}
let radius: CGFloat = if #available(macOS 26, *) { 28 } else { 10 }
let shelf = CGPath(
    roundedRect: CGRect(x: 62, y: 3, width: 1388, height: 82),
    cornerWidth: radius, cornerHeight: radius, transform: nil)
context.saveGState()
context.addPath(shelf)
context.clip()
let tint: [CGFloat] = [0.04, 0.08, 0.22, 0.56, 0.19, 0.24, 0.44, 0.55, 0.36, 0.40, 0.62, 0.53]
let gradient = CGGradient(
    colorSpace: p3, colorComponents: tint, locations: [0, 0.85, 1], count: 3)!
context.drawLinearGradient(
    gradient, start: CGPoint(x: 0, y: 3), end: CGPoint(x: 0, y: 85), options: [])
context.restoreGState()
context.setStrokeColor(CGColor(gray: 1, alpha: 0.36))
context.setLineWidth(0.5)
context.addPath(shelf)
context.strokePath()
let output = CGImageDestinationCreateWithURL(
    URL(fileURLWithPath: args[2]) as CFURL, "public.png" as CFString, 1, nil)!
CGImageDestinationAddImage(output, context.makeImage()!, nil)
precondition(CGImageDestinationFinalize(output))
