// Build-time conversion only. Home reads the same PNG through ImageIO.
import CoreGraphics
import Foundation
import ImageIO

let paths = CommandLine.arguments
let sheet = paths.count == 3 ? URL(fileURLWithPath: paths[1]).lastPathComponent : ""
let (width, height) = switch sheet {
case "Gifts.png": (324, 132)
case "CozyBox.png": (324, 246)
default: (1200, 732)
}
let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
guard paths.count == 3,
    let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: paths[1]) as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
    image.width == width, image.height == height,
    let space = CGColorSpace(name: CGColorSpace.displayP3),
    let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width * 4, space: space, bitmapInfo: layout),
    let data = context.data
else { fatalError("Invalid tree sprite sheet.") }

context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
let pixels = Data(bytes: data, count: width * height * 4)
func validate(_ x: Int, _ y: Int, _ w: Int, _ h: Int) {
    var n = 0
    for row in (3*y)..<(3*(y+h)) {
        for col in (3*x)..<(3*(x+w)) where pixels[(row * width + col) * 4 + 3] > 32 { n += 1 }
    }
    precondition(n > w * h / 16 && n < w * h * 9, "Missing or opaque tree sprite at \(x), \(y)")
}
if sheet == "CozyBox.png" {
    validate(0, 0, 108, 41)
    validate(0, 41, 108, 41)
} else if sheet == "Gifts.png" {
    validate(1, 8, 34, 34)
    validate(37, 2, 28, 40)
    validate(67, 12, 40, 30)
} else {
    for x in [1, 133] { validate(x, 1, 130, 200) }
    validate(265, 1, 130, 160)
    validate(267, 163, 12, 40)
    validate(295, 173, 24, 30)
    validate(360, 169, 34, 34)
    for i in 0..<12 {
        validate(1 + i * 16, 204, 14, 17)
        validate(193 + i * 16, 225, 14, 17)
    }
    for i in 0..<13 { validate(230 + 16 * (i % 7), 204 + 10 * (i / 7), 14, 8) }
    validate(200, 204, 22, 22)
    for x in [1, 101] {
        for i in 0..<5 { validate(x + i * 18, 225, 16, 16) }
    }
}
try pixels.write(to: URL(fileURLWithPath: paths[2]), options: .atomic)
