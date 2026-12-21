import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

public struct ExportedSchedule: Codable, Equatable, Sendable {
    public struct Frame: Codable, Equatable, Sendable {
        public let file: String
        public let from: String

        public init(file: String, from: String) {
            self.file = file
            self.from = from
        }
    }

    public let scene: String
    public let width: Int
    public let height: Int
    public let frames: [Frame]

    public init(scene: String, width: Int, height: Int, frames: [Frame]) {
        self.scene = scene
        self.width = width
        self.height = height
        self.frames = frames
    }
}

public struct ExportResult: Equatable, Sendable {
    public let scene: String
    public let width: Int
    public let height: Int
    public let scheduleURL: URL
    public let frameURLs: [URL]
}

private struct WinterManifest: Decodable {
    struct Scene: Decodable {
        let id: String
        let files: [String: String]
    }

    let season: String
    let scenes: [Scene]
}

/// Exports every frame referenced by a dynamic HEIC's `h24` schedule as an 8-bit sRGB JPEG
/// alongside `<scene>-<width>x<height>.json`.
public func exportFrames(
    from heicURL: URL,
    scene: String,
    to outputDirectory: URL,
    quality: Double = 0.92
) throws -> ExportResult {
    guard !scene.isEmpty, !scene.contains("/"), !scene.contains("\\") else {
        throw DynamicHEICError("Invalid scene name '\(scene)'.")
    }
    guard quality.isFinite, quality > 0.0, quality <= 1.0 else {
        throw DynamicHEICError("JPEG quality \(quality) must be in (0, 1].")
    }
    guard let source = CGImageSourceCreateWithURL(heicURL as CFURL, nil) else {
        throw DynamicHEICError("Failed to read HEIC '\(heicURL.path)'.")
    }
    let count = CGImageSourceGetCount(source)
    guard count > 0 else {
        throw DynamicHEICError("HEIC '\(heicURL.path)' contains no frames.")
    }
    guard case let .h24(h24)? = try readDesktopMetadata(from: source) else {
        throw DynamicHEICError("HEIC '\(heicURL.path)' does not contain apple_desktop:h24 time metadata.")
    }
    guard !h24.ti.isEmpty else {
        throw DynamicHEICError("HEIC '\(heicURL.path)' has an empty h24 time schedule.")
    }

    var timedEntries: [(seconds: Int, index: Int, time: String)] = []
    timedEntries.reserveCapacity(h24.ti.count)
    for entry in h24.ti {
        guard (0..<count).contains(entry.i) else {
            throw DynamicHEICError(
                "HEIC '\(heicURL.path)' schedule references frame \(entry.i) out of 0..<\(count)."
            )
        }
        let (seconds, formatted) = try formatTimeOfDay(fraction: entry.t)
        timedEntries.append((seconds, entry.i, formatted))
    }
    timedEntries.sort { ($0.seconds, $0.index) < ($1.seconds, $1.index) }
    for pair in zip(timedEntries, timedEntries.dropFirst()) where pair.0.seconds == pair.1.seconds {
        throw DynamicHEICError(
            "HEIC '\(heicURL.path)' has duplicate schedule time '\(pair.0.time)'."
        )
    }

    var expectedSize: (Int, Int)?
    for entry in timedEntries {
        let props = CGImageSourceCopyPropertiesAtIndex(source, entry.index, nil) as? [String: Any]
        guard let w = props?[kCGImagePropertyPixelWidth as String] as? Int,
              let h = props?[kCGImagePropertyPixelHeight as String] as? Int,
              w > 0, h > 0 else {
            throw DynamicHEICError("Failed to read pixel size for frame \(entry.index) of '\(heicURL.path)'.")
        }
        if let expected = expectedSize, (w, h) != expected {
            throw DynamicHEICError(
                "Frame \(entry.index) of '\(heicURL.path)' is \(w)x\(h), expected \(expected.0)x\(expected.1)."
            )
        }
        expectedSize = (w, h)
    }
    guard let (width, height) = expectedSize else {
        throw DynamicHEICError("HEIC '\(heicURL.path)' has no valid frames.")
    }

    let resolvedOutDir = URL(fileURLWithPath: outputDirectory.standardizedFileURL.path, isDirectory: true)
    try FileManager.default.createDirectory(at: resolvedOutDir, withIntermediateDirectories: true)

    let stem = "\(scene)-\(width)x\(height)"
    var writtenFrames: [Int: URL] = [:]
    var frameURLs: [URL] = []
    var scheduleFrames: [ExportedSchedule.Frame] = []
    scheduleFrames.reserveCapacity(timedEntries.count)

    for entry in timedEntries {
        let fileName = "\(stem)-\(entry.index).jpg"
        if writtenFrames[entry.index] == nil {
            let destinationURL = resolvedOutDir.appendingPathComponent(fileName)
            try autoreleasepool {
                guard let image = CGImageSourceCreateImageAtIndex(source, entry.index, nil) else {
                    throw DynamicHEICError("Failed to decode frame \(entry.index) of '\(heicURL.path)'.")
                }
                guard let srgbImage = renderSRGB(image) else {
                    throw DynamicHEICError("Failed to convert frame \(entry.index) of '\(heicURL.path)' to sRGB.")
                }
                try writeJPEGAtomically(srgbImage, to: destinationURL, quality: quality)
            }
            writtenFrames[entry.index] = destinationURL
            frameURLs.append(destinationURL)
        }
        scheduleFrames.append(.init(file: fileName, from: entry.time))
    }

    let schedule = ExportedSchedule(scene: scene, width: width, height: height, frames: scheduleFrames)
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    var jsonData = try encoder.encode(schedule)
    jsonData.append(UInt8(ascii: "\n"))
    let scheduleURL = resolvedOutDir.appendingPathComponent("\(stem).json")
    try writeDataAtomically(jsonData, to: scheduleURL)

    return ExportResult(
        scene: scene,
        width: width,
        height: height,
        scheduleURL: scheduleURL,
        frameURLs: frameURLs
    )
}

/// Exports every `.heic` variant listed in `<winterDir>/manifest.json` into `outputDirectory`.
public func exportWinterDirectory(
    _ winterDirectory: URL,
    to outputDirectory: URL,
    quality: Double = 0.92
) throws -> [ExportResult] {
    let baseDir = URL(fileURLWithPath: winterDirectory.standardizedFileURL.path, isDirectory: true)
    let manifestURL = baseDir.appendingPathComponent("manifest.json")
    let manifest: WinterManifest
    do {
        manifest = try JSONDecoder().decode(WinterManifest.self, from: Data(contentsOf: manifestURL))
    } catch {
        throw DynamicHEICError("Failed to read winter manifest '\(manifestURL.path)': \(error.localizedDescription)")
    }
    guard !manifest.scenes.isEmpty else {
        throw DynamicHEICError("Winter manifest '\(manifestURL.path)' contains no scenes.")
    }

    var results: [ExportResult] = []
    for scene in manifest.scenes {
        let heicEntries = scene.files
            .filter { $0.value.hasSuffix(".heic") }
            .sorted { $0.key < $1.key }
        guard !heicEntries.isEmpty else {
            throw DynamicHEICError("Scene '\(scene.id)' in '\(manifestURL.path)' lists no .heic files.")
        }
        for (_, relativePath) in heicEntries {
            let heicURL = URL(fileURLWithPath: relativePath, relativeTo: baseDir).standardizedFileURL
            let result = try exportFrames(
                from: heicURL,
                scene: scene.id,
                to: outputDirectory,
                quality: quality
            )
            results.append(result)
        }
    }
    return results
}

private func formatTimeOfDay(fraction: Double) throws -> (Int, String) {
    guard fraction.isFinite, fraction >= 0.0, fraction < 1.0 else {
        throw DynamicHEICError("Invalid h24 time fraction \(fraction); expected [0, 1).")
    }
    let totalSeconds = min(Int((fraction * 86_400.0).rounded()), 86_399)
    let hours = totalSeconds / 3600
    let minutes = (totalSeconds % 3600) / 60
    let seconds = totalSeconds % 60
    let formatted = seconds == 0
        ? String(format: "%02d:%02d", hours, minutes)
        : String(format: "%02d:%02d:%02d", hours, minutes, seconds)
    return (totalSeconds, formatted)
}

// Windows composes 8-bit desktop wallpapers in sRGB, so convert wide-gamut Display P3 HEIC frames
// through CoreGraphics colour management before JPEG encoding.
private func renderSRGB(_ image: CGImage) -> CGImage? {
    guard let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
    let info = CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    guard let ctx = CGContext(
        data: nil,
        width: image.width,
        height: image.height,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: space,
        bitmapInfo: info
    ) else { return nil }
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    return ctx.makeImage()
}

private func writeJPEGAtomically(_ image: CGImage, to destinationURL: URL, quality: Double) throws {
    let fm = FileManager.default
    let parent = destinationURL.deletingLastPathComponent()
    let tempURL = parent.appendingPathComponent(".\(destinationURL.lastPathComponent).\(UUID().uuidString).tmp")
    defer { try? fm.removeItem(at: tempURL) }

    guard let destination = CGImageDestinationCreateWithURL(
        tempURL as CFURL, UTType.jpeg.identifier as CFString, 1, nil
    ) else {
        throw DynamicHEICError("Failed to create JPEG destination at '\(tempURL.path)'.")
    }
    let options = [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary
    CGImageDestinationAddImage(destination, image, options)
    guard CGImageDestinationFinalize(destination) else {
        throw DynamicHEICError("Failed to finalize JPEG '\(destinationURL.lastPathComponent)'.")
    }
    try replaceFileAtomically(tempURL: tempURL, destinationURL: destinationURL)
}

private func writeDataAtomically(_ data: Data, to destinationURL: URL) throws {
    let fm = FileManager.default
    let parent = destinationURL.deletingLastPathComponent()
    let tempURL = parent.appendingPathComponent(".\(destinationURL.lastPathComponent).\(UUID().uuidString).tmp")
    defer { try? fm.removeItem(at: tempURL) }
    try data.write(to: tempURL, options: .withoutOverwriting)
    try replaceFileAtomically(tempURL: tempURL, destinationURL: destinationURL)
}

private func replaceFileAtomically(tempURL: URL, destinationURL: URL) throws {
    let fm = FileManager.default
    if fm.fileExists(atPath: destinationURL.path) {
        _ = try fm.replaceItemAt(destinationURL, withItemAt: tempURL)
    } else {
        try fm.moveItem(at: tempURL, to: destinationURL)
    }
}
