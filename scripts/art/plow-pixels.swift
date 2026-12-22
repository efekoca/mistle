// The snow pass blends encoded, premultiplied BGRA in Display P3.
import CoreGraphics
import Foundation
import ImageIO

let paths = CommandLine.arguments
let width = 660, height = 309
let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
guard paths.count == 3,
    let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: paths[1]) as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
    image.width == width, image.height == height,
    let space = CGColorSpace(name: CGColorSpace.displayP3),
    let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width * 4, space: space, bitmapInfo: layout),
    let data = context.data
else { fatalError("Expected a 660 × 309 plow sprite sheet.") }

context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
let pixels = Data(bytes: data, count: width * height * 4)
func validate(_ x: Int, _ y: Int, _ w: Int, _ h: Int) {
    let rows = (3 * y)..<(3 * (y + h))
    let cols = (3 * x)..<(3 * (x + w))
    var visible = 0
    for row in (rows.lowerBound - 1)...rows.upperBound {
        for col in (cols.lowerBound - 1)...cols.upperBound {
            let alpha = pixels[(row * width + col) * 4 + 3]
            if rows.contains(row) && cols.contains(col) {
                if alpha > 32 { visible += 1 }
            } else {
                precondition(alpha == 0, "Plow sprite spills into gutter at \(col), \(row)")
            }
        }
    }
    precondition(visible > w * h / 2 && visible < w * h * 9, "Missing or opaque plow sprite at \(x), \(y)")
}
validate(1, 1, 120, 59)
validate(1, 62, 94, 17)
validate(97, 62, 50, 40)
validate(149, 62, 34, 34)
validate(185, 62, 34, 34)
for x in [123, 153, 183] {
    validate(x, 1, 28, 28)
    validate(x, 31, 28, 26)
}
try pixels.write(to: URL(fileURLWithPath: paths[2]), options: .atomic)
