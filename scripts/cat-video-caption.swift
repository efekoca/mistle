// Rasterize the review caption once, including on ffmpeg builds without drawtext.
import AppKit

let width = 308, height = 36
let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
NSColor(calibratedRed: 0.04, green: 0.09, blue: 0.17, alpha: 0.88).setFill()
NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: width, height: height),
             xRadius: 8, yRadius: 8).fill()
let text = NSAttributedString(
    string: "Kar birikmesi \(CommandLine.arguments[1])× hızlandırılmış",
    attributes: [.font: NSFont.systemFont(ofSize: 17, weight: .medium),
                 .foregroundColor: NSColor.white])
let size = text.size()
text.draw(at: NSPoint(x: (CGFloat(width) - size.width) / 2, y: (CGFloat(height) - size.height) / 2))
NSGraphicsContext.current = nil
try bitmap.representation(using: .png, properties: [:])!.write(
    to: URL(fileURLWithPath: CommandLine.arguments[2]))
