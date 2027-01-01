import CryptoKit
import Foundation
import ImageIO
import UniformTypeIdentifiers

struct Manifest: Decodable {
    struct Scene: Decodable {
        let id: String
        let `default`: Bool
        let files: [String: String]
    }
    let season: String
    let scenes: [Scene]
}

func fail(_ message: String) -> Never {
    fputs("Wallpaper packaging failed: \(message)\n", stderr)
    exit(1)
}

guard CommandLine.arguments.count == 3 else {
    fail("expected a winter source directory and a staged Mistle.app")
}
let winter = URL(fileURLWithPath: CommandLine.arguments[1])
let app = URL(fileURLWithPath: CommandLine.arguments[2])
let wallpapers = app.appendingPathComponent("Contents/Resources/Wallpapers")
let previews = app.appendingPathComponent("Contents/Helpers/Home.app/Contents/Resources/Wallpapers")

// ImageIO can accept truncated files. Pin the approved bytes in copy order:
// cat "$dir"/{16x9.heic,21x9.heic,preview-day.jpg,preview-night.jpg} | shasum -a 256
let approved = [
    "alpine-village": "87479abc65c7a12f9425574fc098aefc0eff752f7c8f6b460318053158ab3103",
    "pine-valley": "6ef9d1ae78b623eb86254acbb9890f6861b753b6951c82b3d26fc4b115f4de42",
    "aurora-fjord": "ba7da1e7841ce4dfabd4ce0c1ff114f66cd57de5f84e03119f04085dbb656df2",
    "lantern-bridge": "4727e42f23811dd9fd55fa75a2e30f30cacf49ab9e5f40e0ddd881d48e5d36ec",
]

// Pin each 16:10 file separately to keep the original checksums stable.
// shasum -a 256 "$dir/16x10.heic"
let approvedLaptop = [
    "alpine-village": "492a6d59ba1415ad9508a37b4b6e07284eefce7926295c30cb3c5074c78f97a5",
    "pine-valley": "1b802f752706a5caad1b3508ddfbc56150d52ea45442ff534ff6af7bca718839",
    "aurora-fjord": "d870a97e52e94082677b7469b2bea26e624dd358e900075d50cf771b076c5340",
    "lantern-bridge": "18f7555a807e0417688a3f646d807a4460f6beb84f4815ed43df24802e4dcbb2",
]

func install(_ scene: Manifest.Scene, _ key: String, _ file: String, width: Int, height: Int, preview: String? = nil) throws -> URL {
    let path = "\(scene.id)/\(file)"
    guard scene.files[key] == path else { fail("manifest.json: expected \(key) = \(path)") }
    guard let data = try? Data(contentsOf: winter.appendingPathComponent(path)) else {
        fail("missing or unreadable source: \(path)")
    }
    let (type, frames) = preview == nil ? (UTType.heic, 4) : (UTType.jpeg, 1)
    guard let images = CGImageSourceCreateWithData(data as CFData, nil),
          CGImageSourceGetType(images) as String? == type.identifier,
          CGImageSourceGetCount(images) == frames else {
        fail("\(path): expected \(frames) frame(s) of type \(type.identifier)")
    }
    if preview == nil {
        guard let metadata = CGImageSourceCopyMetadataAtIndex(images, 0, nil),
              CGImageMetadataCopyStringValueWithPath(metadata, nil, "apple_desktop:h24" as CFString) != nil else {
            fail("\(path): missing dynamic wallpaper metadata")
        }
    }
    let sizes = (0..<frames).map { index in
        guard let props = CGImageSourceCopyPropertiesAtIndex(images, index, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int,
              let h = props[kCGImagePropertyPixelHeight] as? Int else {
            fail("\(path): invalid frame \(index)")
        }
        if preview == nil {
            guard props[kCGImagePropertyDepth] as? Int == 10,
                  props[kCGImagePropertyProfileName] as? String == "Display P3" else {
                fail("\(path): expected 10-bit Display P3 at frame \(index)")
            }
        }
        return "\(w)x\(h)"
    }
    guard sizes.allSatisfy({ $0 == "\(width)x\(height)" }) else {
        fail("\(path): expected \(width)x\(height), got \(sizes)")
    }
    // Preserve the dynamic HEIC metadata and the original 1600px Retina JPEGs.
    let suffix = preview.map { "\($0).jpg" } ?? "\(sizes[0]).heic"
    let destination = (preview == nil ? wallpapers : previews).appendingPathComponent("\(scene.id)-\(suffix)")
    try data.write(to: destination, options: .withoutOverwriting)
    return destination
}

do {
    let data = try Data(contentsOf: winter.appendingPathComponent("manifest.json"))
    let manifest = try JSONDecoder().decode(Manifest.self, from: data)
    guard manifest.season == "winter", manifest.scenes.count == approved.count,
          Set(manifest.scenes.map(\.id)) == Set(approved.keys),
          manifest.scenes.filter(\.default).map(\.id) == ["aurora-fjord"] else {
        fail("manifest.json: expected the four approved winter scenes with aurora-fjord as the only default")
    }
    for scene in manifest.scenes {
        guard let pin = approvedLaptop[scene.id], pin.count == 64, pin.allSatisfy(\.isHexDigit) else {
            fail("\(scene.id)/16x10.heic: missing or invalid approved SHA-256")
        }
    }
    for directory in [wallpapers, previews] {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
    }
    for scene in manifest.scenes {
        let copies = try [
            install(scene, "landscape", "16x9.heic", width: 3840, height: 2160),
            install(scene, "ultrawide", "21x9.heic", width: 5120, height: 2160),
            install(scene, "previewDay", "preview-day.jpg", width: 1600, height: 900, preview: "day"),
            install(scene, "previewNight", "preview-night.jpg", width: 1600, height: 900, preview: "night"),
        ]
        var digest = SHA256()
        for copy in copies { try digest.update(data: Data(contentsOf: copy)) }
        let checksum = digest.finalize().map { String(format: "%02x", $0) }.joined()
        guard checksum == approved[scene.id] else {
            fail("\(scene.id): packaged HEICs and previews do not match the approved files (SHA-256)")
        }
        let laptop = try install(scene, "laptop", "16x10.heic", width: 3840, height: 2400)
        let laptopDigest = SHA256.hash(data: try Data(contentsOf: laptop))
        guard laptopDigest.map({ String(format: "%02x", $0) }).joined() == approvedLaptop[scene.id] else {
            fail("\(scene.id): packaged 16x10.heic does not match the approved file (SHA-256)")
        }
    }
} catch {
    fail(String(describing: error))
}
