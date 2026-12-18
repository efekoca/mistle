import CoreGraphics
import Foundation
import ImageIO

struct Art: Decodable {
    struct Atlas: Decodable {
        let sizePt, sizePx: [Int]
        let scale, gutterPt, bytesPerCoat, tileCount: Int
        let tileOrder: [String]
        let boxes: [String: [Int]]
    }
    let atlas: Atlas
}

let input = URL(fileURLWithPath: CommandLine.arguments[1])
let output = URL(fileURLWithPath: CommandLine.arguments[2])
let json = try Data(contentsOf: input.appendingPathComponent("cat-parts.json"))
let atlas = try JSONDecoder().decode(Art.self, from: json).atlas
let width = atlas.sizePx[0], height = atlas.sizePx[1]
let bytes = width * height * 4
precondition(atlas.scale == 3 && atlas.gutterPt == 1 && atlas.sizePx == atlas.sizePt.map { 3 * $0 })
precondition(bytes == atlas.bytesPerCoat && bytes <= 3_850_000)
precondition(atlas.tileCount == atlas.tileOrder.count && Set(atlas.tileOrder) == Set(atlas.boxes.keys))

// Reserve each tile's entire gutter, even where two neighbours are transparent.
var reserved = Set<Int>()
for name in atlas.tileOrder {
    let box = atlas.boxes[name]!
    let x = box[0], y = box[1], w = box[2], h = box[3]
    precondition(x > 0 && y > 0 && w > 0 && h > 0 && x + w < width / 3 && y + h < height / 3, name)
    for row in (y-1)...(y+h) {
        for col in (x-1)...(x+w) {
            precondition(reserved.insert(row * width + col).inserted, "Overlapping gutter at \(name)")
        }
    }
}

let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
for coat in ["ginger", "grey", "black", "white"] {
    let url = input.appendingPathComponent("Cat-\(coat).png")
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
        let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
        image.width == width, image.height == height,
        image.colorSpace?.name == CGColorSpace.displayP3,
        let space = CGColorSpace(name: CGColorSpace.displayP3),
        let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: width * 4, space: space, bitmapInfo: layout),
        let data = context.data
    else { fatalError("Expected \(width) × \(height) Display P3 sheet at \(url.path)") }

    context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    let pixels = Data(bytes: data, count: bytes)
    var inside = [Bool](repeating: false, count: width * height)
    for name in atlas.tileOrder {
        let box = atlas.boxes[name]!
        let x = box[0], y = box[1], w = box[2], h = box[3]
        var visible = 0
        for row in (3*y)..<(3*(y+h)) {
            for col in (3*x)..<(3*(x+w)) {
                let i = row * width + col
                inside[i] = true
                if pixels[4*i+3] > 32 { visible += 1 }
            }
        }
        let stripe = name.hasPrefix("cat-puppet-") && name.contains("stripes")
        let thin = name.contains("face") || name.contains("snow") || name.hasPrefix("cat-puppet-")
        let present = coat == "white" && stripe ? visible == 0 : visible > (thin ? 0 : w*h/2)
        precondition(present && visible < 9*w*h, "Missing or opaque \(name)")
    }
    for i in inside.indices {
        let offset = 4*i
        let alpha = pixels[offset+3]
        precondition(inside[i] || alpha == 0, "Stray pixel at \(i % width), \(i / width)")
        precondition(max(pixels[offset], pixels[offset+1], pixels[offset+2]) <= alpha)
    }
    try pixels.write(to: output.appendingPathComponent("cat-\(coat).bgra"), options: .atomic)
    print("\(coat): \(atlas.tileCount) tiles, \(width) × \(height), \(bytes) bytes")
}
