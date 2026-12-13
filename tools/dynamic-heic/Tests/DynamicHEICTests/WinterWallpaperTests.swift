import CryptoKit
import Foundation
import ImageIO
import UniformTypeIdentifiers
import XCTest

final class WinterWallpaperTests: XCTestCase {
    private struct Manifest: Decodable {
        struct Format: Decodable {
            let times: [String: String]
            let appearanceIndices: [String: Int]
        }

        struct Scene: Decodable {
            let id: String
            let files: [String: String]
        }

        let format: Format
        let scenes: [Scene]
    }

    private struct H24: Decodable {
        struct Entry: Decodable {
            let i: Int
            let t: Double
        }

        let ti: [Entry]
        let ap: [String: Int]
    }

    private let schedule = [("dawn", 390), ("day", 720), ("dusk", 1050), ("night", 1320)]

    func testWinterWallpapers() throws {
        let directory = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../../../assets/art/wallpapers/winter", isDirectory: true)
            .standardizedFileURL
        let data = try Data(contentsOf: directory.appendingPathComponent("manifest.json"))
        let manifest = try JSONDecoder().decode(Manifest.self, from: data)
        XCTAssertEqual(manifest.scenes.map(\.id).sorted(), [
            "alpine-village", "aurora-fjord", "lantern-bridge", "pine-valley",
        ])
        XCTAssertEqual(manifest.format.times, Dictionary(uniqueKeysWithValues: schedule.map { phase, minutes in
            (phase, String(format: "%02d:%02d", minutes / 60, minutes % 60))
        }))
        XCTAssertEqual(manifest.format.appearanceIndices, ["light": 1, "dark": 3])

        let variants = [
            ("landscape", "16x9.heic", 3840, 2160),
            ("laptop", "16x10.heic", 3840, 2400),
            ("ultrawide", "21x9.heic", 5120, 2160),
        ]
        var paths = Set<URL>()
        for scene in manifest.scenes {
            for (variant, file, width, height) in variants {
                let path = try XCTUnwrap(scene.files[variant], "\(scene.id) missing \(variant)")
                XCTAssertEqual(path, "\(scene.id)/\(file)")
                let url = directory.appendingPathComponent(path).standardizedFileURL
                XCTAssertTrue(paths.insert(url).inserted, "Duplicate wallpaper: \(path)")
                try checkWallpaper(url, width: width, height: height, path: path)
            }
        }
        XCTAssertEqual(paths.count, 12)
    }

    private func checkWallpaper(_ url: URL, width: Int, height: Int, path: String) throws {
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil), path)
        XCTAssertEqual(CGImageSourceGetType(source) as String?, UTType.heic.identifier, path)
        XCTAssertEqual(CGImageSourceGetCount(source), schedule.count, path)
        XCTAssertEqual(CGImageSourceGetPrimaryImageIndex(source), 0, path)

        let metadata = try XCTUnwrap(CGImageSourceCopyMetadataAtIndex(source, 0, nil), path)
        let tag = try XCTUnwrap(CGImageMetadataCopyTagWithPath(metadata, nil, "apple_desktop:h24" as CFString), path)
        XCTAssertEqual(CGImageMetadataTagCopyNamespace(tag) as String?, "http://ns.apple.com/namespace/1.0/", path)
        let value = try XCTUnwrap(CGImageMetadataTagCopyValue(tag) as? String, path)
        let plist = try XCTUnwrap(Data(base64Encoded: value), path)
        let h24 = try PropertyListDecoder().decode(H24.self, from: plist)
        XCTAssertEqual(h24.ap, ["l": 1, "d": 3], path)
        XCTAssertEqual(h24.ti.count, schedule.count, path)
        for (index, entry) in h24.ti.prefix(schedule.count).enumerated() {
            let (phase, minutes) = schedule[index]
            XCTAssertEqual(entry.i, index, "\(path) \(phase)")
            XCTAssertEqual(entry.t * 1440, Double(minutes), accuracy: 1e-8, "\(path) \(phase)")
        }

        var digests = Set<SHA256.Digest>()
        for index in schedule.indices {
            try autoreleasepool {
                let label = "\(path) frame \(index) (\(schedule[index].0))"
                // Open each index independently and force ImageIO to decode the entire raster.
                let frameSource = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil), label)
                let properties = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(frameSource, index, nil)
                    as? [String: Any], label)
                XCTAssertEqual(properties[kCGImagePropertyPixelWidth as String] as? Int, width, label)
                XCTAssertEqual(properties[kCGImagePropertyPixelHeight as String] as? Int, height, label)
                XCTAssertEqual(properties[kCGImagePropertyDepth as String] as? Int, 10, label)
                XCTAssertEqual(properties[kCGImagePropertyProfileName as String] as? String, "Display P3", label)
                let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(frameSource, index, nil), label)
                XCTAssertEqual(image.width, width, label)
                XCTAssertEqual(image.height, height, label)
                XCTAssertEqual(image.bitsPerComponent, 10, label)
                XCTAssertEqual(image.colorSpace?.name, CGColorSpace.displayP3, label)
                let pixels = try XCTUnwrap(image.dataProvider?.data, label) as Data
                XCTAssertEqual(pixels.count, image.bytesPerRow * image.height, label)
                XCTAssertEqual(CGImageSourceGetStatusAtIndex(frameSource, index), .statusComplete, label)
                XCTAssertTrue(digests.insert(SHA256.hash(data: pixels)).inserted, "Repeated pixels: \(label)")
            }
        }
    }
}
