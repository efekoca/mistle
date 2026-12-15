// Composite the premultiplied Metal surface over a fixed Display P3 backdrop.
import CoreGraphics
import Foundation
import ImageIO

let width = 1200, height = 432, stride = width * 4
let p3 = CGColorSpace(name: CGColorSpace.displayP3)!
let context = CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8,
    bytesPerRow: 0, space: p3, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!

// The bottom 144 points of a 400 x 626 pt display.
let file = URL(fileURLWithPath: CommandLine.arguments[1]) as CFURL
let source = CGImageSourceCreateWithURL(file, nil)!
let night = CGImageSourceCreateImageAtIndex(source, 3, nil)!
context.scaleBy(x: 3, y: 3)
context.interpolationQuality = .high
let skyWidth = CGFloat(night.width) * 626 / CGFloat(night.height)
context.draw(night, in: CGRect(x: (400 - skyWidth) / 2, y: 0, width: skyWidth, height: 626))
let shelf = CGPath(
    roundedRect: CGRect(x: 56, y: -53, width: 288, height: 82),
    cornerWidth: 20, cornerHeight: 20, transform: nil)
context.saveGState()
context.addPath(shelf)
context.clip()
let tint: [CGFloat] = [0.04, 0.08, 0.22, 0.56, 0.19, 0.24, 0.44, 0.55, 0.36, 0.40, 0.62, 0.53]
let gradient = CGGradient(
    colorSpace: p3, colorComponents: tint, locations: [0, 0.85, 1], count: 3)!
context.drawLinearGradient(
    gradient, start: CGPoint(x: 0, y: -53), end: CGPoint(x: 0, y: 29), options: [])
context.restoreGState()
context.setStrokeColor(CGColor(gray: 1, alpha: 0.36))
context.setLineWidth(0.5)
context.addPath(shelf)
context.strokePath()

let background = context.makeImage()!
let info: CGBitmapInfo = [
    .byteOrder32Little, CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue),
]
let output = CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8,
    bytesPerRow: stride, space: p3, bitmapInfo: info.rawValue)!
let box = CGRect(x: 0, y: 0, width: width, height: height)
var pixels = Data(count: stride * height)
while true {
    let bytes = pixels.withUnsafeMutableBytes { fread($0.baseAddress!, 1, $0.count, stdin) }
    if bytes == 0 && feof(stdin) != 0 { break }
    precondition(bytes == pixels.count, "Incomplete Metal frame")
    autoreleasepool {
        let frame = CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: stride, space: p3, bitmapInfo: info,
            provider: CGDataProvider(data: pixels as CFData)!, decode: nil,
            shouldInterpolate: false, intent: .defaultIntent)!
        output.draw(background, in: box)
        output.draw(frame, in: box)
        output.flush()
        precondition(fwrite(output.data!, stride, height, stdout) == height)
    }
}
