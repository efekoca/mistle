import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let appleDesktopURI = "http://ns.apple.com/namespace/1.0/"
let appleDesktopPrefix = "apple_desktop"

public struct Manifest: Codable, Equatable, Sendable {
    public struct Frame: Codable, Equatable, Sendable {
        public let image: String
        public let time: String
        public init(image: String, time: String) { self.image = image; self.time = time }
    }

    public let frames: [Frame]
    public let light: Int
    public let dark: Int
    public init(frames: [Frame], light: Int, dark: Int) {
        self.frames = frames
        self.light = light
        self.dark = dark
    }
}

public struct Appearance: Codable, Equatable, Sendable {
    public let l: Int
    public let d: Int
    public init(l: Int, d: Int) { self.l = l; self.d = d }
}

public struct H24Metadata: Codable, Equatable, Sendable {
    public struct Entry: Codable, Equatable, Sendable {
        public let i: Int
        public let t: Double
        public init(i: Int, t: Double) { self.i = i; self.t = t }
    }

    public let ap: Appearance?
    public let ti: [Entry]
    public init(ap: Appearance?, ti: [Entry]) { self.ap = ap; self.ti = ti }
}

public struct DynamicHEICError: LocalizedError, Equatable, Sendable {
    public let message: String
    public var errorDescription: String? { message }
    public init(_ message: String) { self.message = message }
}

public func write(manifestAt manifestURL: URL, to outputURL: URL, quality: Double = 0.9) throws {
    let manifest: Manifest
    do {
        manifest = try JSONDecoder().decode(Manifest.self, from: Data(contentsOf: manifestURL))
    } catch {
        throw DynamicHEICError("Failed to read manifest '\(manifestURL.path)': \(error.localizedDescription)")
    }
    try write(manifest: manifest, baseDirectory: manifestURL.deletingLastPathComponent(), to: outputURL, quality: quality)
}

public func write(manifest: Manifest, baseDirectory: URL, to outputURL: URL, quality: Double = 0.9) throws {
    let minutesList = try validate(manifest)
    let h24 = H24Metadata(
        ap: Appearance(l: manifest.light, d: manifest.dark),
        ti: minutesList.enumerated().map { H24Metadata.Entry(i: $0, t: Double($1) / 1440.0) }
    )
    let xmpMetadata = try makeH24Metadata(h24)

    let fm = FileManager.default
    let baseDir = URL(fileURLWithPath: baseDirectory.path, isDirectory: true)
    let resolvedOutput = outputURL.standardizedFileURL
    let parentDir = resolvedOutput.deletingLastPathComponent()
    try fm.createDirectory(at: parentDir, withIntermediateDirectories: true)

    let tempURL = parentDir.appendingPathComponent(".\(resolvedOutput.lastPathComponent).\(UUID().uuidString).tmp")
    defer { try? fm.removeItem(at: tempURL) }

    guard let destination = CGImageDestinationCreateWithURL(
        tempURL as CFURL, UTType.heic.identifier as CFString, manifest.frames.count, nil
    ) else {
        throw DynamicHEICError("Failed to create HEIC destination at '\(tempURL.path)'.")
    }

    let options = [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary
    var expectedSize: (Int, Int)?

    for (index, frame) in manifest.frames.enumerated() {
        try autoreleasepool {
            let imageURL = URL(fileURLWithPath: frame.image, relativeTo: baseDir).standardizedFileURL
            guard !frame.image.isEmpty,
                  let source = CGImageSourceCreateWithURL(imageURL as CFURL, nil),
                  let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
                  image.width > 0, image.height > 0 else {
                throw DynamicHEICError("Frame \(index) image '\(frame.image)' could not be read.")
            }
            if let expected = expectedSize, (image.width, image.height) != expected {
                throw DynamicHEICError(
                    "Frame \(index) has size \(image.width)x\(image.height), expected \(expected.0)x\(expected.1)."
                )
            }
            expectedSize = (image.width, image.height)

            guard let p3Image = renderDisplayP3(image) else {
                throw DynamicHEICError("Frame \(index) could not be converted to Display P3.")
            }
            if index == 0 {
                CGImageDestinationAddImageAndMetadata(destination, p3Image, xmpMetadata, options)
            } else {
                CGImageDestinationAddImage(destination, p3Image, options)
            }
        }
    }

    guard CGImageDestinationFinalize(destination) else {
        throw DynamicHEICError("Failed to finalize HEIC output.")
    }

    if fm.fileExists(atPath: resolvedOutput.path) {
        _ = try fm.replaceItemAt(resolvedOutput, withItemAt: tempURL)
    } else {
        try fm.moveItem(at: tempURL, to: resolvedOutput)
    }
}

private func validate(_ manifest: Manifest) throws -> [Int] {
    guard !manifest.frames.isEmpty else {
        throw DynamicHEICError("Manifest must contain at least one frame.")
    }
    var minutesList: [Int] = []
    for (i, frame) in manifest.frames.enumerated() {
        guard let m = parseMinutes(frame.time) else {
            throw DynamicHEICError("Frame \(i) has invalid time '\(frame.time)'; expected HH:MM (00:00–23:59).")
        }
        if let prev = minutesList.last, m <= prev {
            throw DynamicHEICError("Frame \(i) time '\(frame.time)' is not strictly after '\(manifest.frames[i - 1].time)'.")
        }
        minutesList.append(m)
    }
    for (role, idx) in [("light", manifest.light), ("dark", manifest.dark)] where !(0..<manifest.frames.count).contains(idx) {
        throw DynamicHEICError("Manifest '\(role)' index \(idx) is out of range 0..<\(manifest.frames.count).")
    }
    return minutesList
}

private func parseMinutes(_ value: String) -> Int? {
    let b = Array(value.utf8)
    guard b.count == 5, b[2] == UInt8(ascii: ":") else { return nil }
    let d = [b[0], b[1], b[3], b[4]].map { Int($0) - Int(UInt8(ascii: "0")) }
    guard d.allSatisfy({ (0...9).contains($0) }) else { return nil }
    let hour = d[0] * 10 + d[1], minute = d[2] * 10 + d[3]
    return hour <= 23 && minute <= 59 ? hour * 60 + minute : nil
}

private func makeH24Metadata(_ h24: H24Metadata) throws -> CGImageMetadata {
    let encoder = PropertyListEncoder()
    encoder.outputFormat = .binary
    let base64 = try encoder.encode(h24).base64EncodedString()

    let metadata = CGImageMetadataCreateMutable()
    let uri = appleDesktopURI as CFString
    let prefix = appleDesktopPrefix as CFString
    guard CGImageMetadataRegisterNamespaceForPrefix(metadata, uri, prefix, nil),
          let tag = CGImageMetadataTagCreate(uri, prefix, "h24" as CFString, .string, base64 as CFString),
          CGImageMetadataSetTagWithPath(metadata, nil, "\(appleDesktopPrefix):h24" as CFString, tag) else {
        throw DynamicHEICError("Failed to attach apple_desktop:h24 XMP metadata.")
    }
    return metadata
}

// ImageIO encodes 10-bit HEIC when given 16-bit Display P3 input.
private func renderDisplayP3(_ image: CGImage) -> CGImage? {
    guard let space = CGColorSpace(name: CGColorSpace.displayP3) else { return nil }
    let info = CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue
    guard let ctx = CGContext(
        data: nil, width: image.width, height: image.height,
        bitsPerComponent: 16, bytesPerRow: 0, space: space, bitmapInfo: info
    ) else { return nil }
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    return ctx.makeImage()
}
