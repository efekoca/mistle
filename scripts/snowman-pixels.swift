import CoreGraphics
import Foundation
import ImageIO

// Keep the intrinsic viewBoxes in points. The renderer applies tilt and scale.
enum Fabric { case rubyGold, sapphireSilver, none }
let tiles: [(String, Int, Int, Double, Double, Fabric)] = [
    ("hat-top", 4, 4, 48, 30, .rubyGold),
    ("hat-beanie", 60, 4, 36, 31.5, .sapphireSilver),
    ("hat-beanie-small", 104, 4, 36, 31.5, .sapphireSilver),
    ("scarf", 4, 44, 27.5, 29, .rubyGold),
    ("scarf-small", 40, 44, 27.5, 29, .rubyGold),
    ("scarf", 76, 44, 27.5, 29, .sapphireSilver),
    ("scarf-small", 112, 44, 27.5, 29, .sapphireSilver),
    ("coal-1", 4, 84, 5, 5, .none),
    ("coal-2", 20, 84, 5, 5, .none),
    ("coal-3", 36, 84, 5, 5, .none),
    ("coal-small", 52, 84, 5, 5, .none),
    ("nose-carrot", 68, 84, 12, 5, .none),
    ("nose-carrot-small", 88, 84, 12, 5, .none),
]

let paths = CommandLine.arguments
if paths.count == 6, paths[1] == "--uses" {
    for (name, x, y, w, h, fabric) in tiles {
        let paint = switch fabric {
        case .rubyGold: #" color="\#(paths[2])" fill="\#(paths[3])""#
        case .sapphireSilver: #" color="\#(paths[4])" fill="\#(paths[5])""#
        case .none: ""
        }
        print("""
            <use href="#\(name)" x="\(x)" y="\(y)" width="\(w)" height="\(h)"\(paint)/>
            """)
    }
    exit(0)
}

let scale = 6
let width = 160 * scale, height = 96 * scale
let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
guard paths.count == 3,
    let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: paths[1]) as CFURL, nil),
    let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
    image.width == width, image.height == height,
    let space = CGColorSpace(name: CGColorSpace.displayP3),
    let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width * 4, space: space, bitmapInfo: layout),
    let data = context.data
else { fatalError("Expected a 960 × 576 snowman sprite sheet.") }

context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
let pixels = Data(bytes: data, count: width * height * 4)
var alpha = stride(from: 3, to: pixels.count, by: 4).map { pixels[$0] }
for (name, x, y, w, h, _) in tiles {
    let rows = (scale * y)..<(scale * y + Int(h * Double(scale)))
    let cols = (scale * x)..<(scale * x + Int(w * Double(scale)))
    var visible = 0
    for row in rows {
        for col in cols {
            let index = row * width + col
            if alpha[index] > 32 { visible += 1 }
            alpha[index] = 0
        }
    }
    let area = rows.count * cols.count
    precondition(visible > area / 4 && visible < area, "Missing or opaque \(name) at \(x), \(y)")
}
precondition(alpha.allSatisfy { $0 == 0 }, "Snowman pixels outside sprite bounds")
try pixels.write(to: URL(fileURLWithPath: paths[2]), options: .atomic)
