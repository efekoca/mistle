// The offline SVG uses and the build-time gutter checks share one layout in points.
import CoreGraphics
import Foundation
import ImageIO

let tiles = [
    ("scarf-tail", 87, 49, 31, 16),
    ("arm-far", 120, 49, 24, 13),
    ("light-on", 43, 24, 22, 22),
    ("lantern", 91, 24, 16, 22),
    ("hand", 31, 61, 11, 8),
    ("thigh-far", 55, 64, 7, 15),
    ("shin-far", 147, 24, 7, 20),
    ("boot-far", 16, 61, 13, 11),
    ("thigh-near", 64, 64, 7, 15),
    ("shin-near", 146, 49, 7, 20),
    ("boot-near", 1, 61, 13, 11),
    ("torso", 109, 24, 21, 20),
    ("cloak", 1, 24, 40, 23),
    ("arm-near", 132, 24, 13, 20),
    ("head", 1, 1, 32, 21),
    ("hat", 103, 1, 52, 21),
    ("snow", 1, 49, 52, 10),
    ("glint", 44, 61, 5, 5),
    ("scarf", 55, 49, 30, 13),
    ("head-blink", 35, 1, 32, 21),
    ("head-happy", 69, 1, 32, 21),
    ("light-steady", 67, 24, 22, 22),
]

let paths = CommandLine.arguments
if paths.count == 4, paths[1] == "--uses" {
    for (name, x, y, w, h) in tiles {
        print("""
            <use href="#vis-\(name)" x="\(x)" y="\(y)" width="\(w)" height="\(h)" color="\(paths[2])" fill="\(paths[3])"/>
            """)
    }
    exit(0)
}

let width = 468, height = 240
let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
guard paths.count == 3,
    let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: paths[1]) as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
    image.width == width, image.height == height,
    let space = CGColorSpace(name: CGColorSpace.displayP3),
    let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width * 4, space: space, bitmapInfo: layout),
    let data = context.data
else { fatalError("Expected a 468 × 240 visitor sprite sheet.") }

context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
let pixels = Data(bytes: data, count: width * height * 4)
for (name, x, y, w, h) in tiles {
    let rows = (3 * y)..<(3 * (y + h))
    let cols = (3 * x)..<(3 * (x + w))
    var visible = 0
    for row in (rows.lowerBound - 3)..<(rows.upperBound + 3) {
        for col in (cols.lowerBound - 3)..<(cols.upperBound + 3) {
            let alpha = pixels[(row * width + col) * 4 + 3]
            if rows.contains(row) && cols.contains(col) {
                if alpha > 32 { visible += 1 }
            } else {
                precondition(alpha == 0, "Visitor \(name) spills into gutter at \(col), \(row)")
            }
        }
    }
    precondition(visible > w * h / 2 && visible < w * h * 9, "Missing or opaque visitor \(name)")
}
try pixels.write(to: URL(fileURLWithPath: paths[2]), options: .atomic)
