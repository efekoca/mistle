import Foundation
import ImageIO

public enum DesktopMetadata: Equatable, Sendable {
    case h24(H24Metadata)
    case apr(Appearance)
}

public struct HEICInfo: Equatable, Sendable {
    public struct Frame: Equatable, Sendable {
        public let width: Int
        public let height: Int
        public let bitDepth: Int?
        public let colorSpaceName: String?
    }

    public let frames: [Frame]
    public let metadata: DesktopMetadata?
}

public func read(_ url: URL) throws -> HEICInfo {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else {
        throw DynamicHEICError("Failed to read HEIC '\(url.path)'.")
    }
    let count = CGImageSourceGetCount(source)
    guard count > 0 else {
        throw DynamicHEICError("HEIC '\(url.path)' contains no frames.")
    }

    let frames: [HEICInfo.Frame] = try (0..<count).map { i in
        let props = CGImageSourceCopyPropertiesAtIndex(source, i, nil) as? [String: Any]
        guard let w = props?[kCGImagePropertyPixelWidth as String] as? Int,
              let h = props?[kCGImagePropertyPixelHeight as String] as? Int else {
            throw DynamicHEICError("Failed to read properties for frame \(i) of '\(url.path)'.")
        }
        return .init(
            width: w,
            height: h,
            bitDepth: props?[kCGImagePropertyDepth as String] as? Int,
            colorSpaceName: props?[kCGImagePropertyProfileName as String] as? String
        )
    }

    return HEICInfo(frames: frames, metadata: try readDesktopMetadata(from: source))
}

private func readDesktopMetadata(from source: CGImageSource) throws -> DesktopMetadata? {
    guard let meta = CGImageSourceCopyMetadataAtIndex(source, 0, nil) else { return nil }
    if let raw = CGImageMetadataCopyStringValueWithPath(meta, nil, "\(appleDesktopPrefix):h24" as CFString) as String? {
        return .h24(try decodePlist(H24Metadata.self, base64: raw, tag: "h24"))
    }
    if let raw = CGImageMetadataCopyStringValueWithPath(meta, nil, "\(appleDesktopPrefix):apr" as CFString) as String? {
        return .apr(try decodePlist(Appearance.self, base64: raw, tag: "apr"))
    }
    return nil
}

private func decodePlist<T: Decodable>(_ type: T.Type, base64: String, tag: String) throws -> T {
    guard let data = Data(base64Encoded: base64, options: .ignoreUnknownCharacters) else {
        throw DynamicHEICError("Tag 'apple_desktop:\(tag)' is not valid base64.")
    }
    return try PropertyListDecoder().decode(type, from: data)
}
