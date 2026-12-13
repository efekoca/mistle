import Foundation
import ImageIO

enum WallpaperArtwork {
    #if compiler(>=6.2)
    @concurrent
    #endif
    static func load(
        _ scene: WinterScene, time: PreviewTime, aspect: CGFloat = 16 / 9,
        bundleURL: URL = Bundle.main.bundleURL
    ) async -> CGImage? {
        // Mistle.app/Contents/Helpers/Home.app shares the outer app's full-size artwork.
        let contents = bundleURL.deletingLastPathComponent().deletingLastPathComponent()
        let index = time == .day ? 1 : 3
        // The geometric midpoint matches the desktop's logarithmic aspect distance.
        var sizes = ["3840x2160"]
        if aspect < sqrt((16.0 / 10) * (16.0 / 9)) {
            sizes.insert("3840x2400", at: 0)
        } else if aspect > sqrt((16.0 / 9) * (5120.0 / 2160)) {
            sizes.insert("5120x2160", at: 0)
        }
        for size in sizes {
            let url = contents.appendingPathComponent(
                "Resources/Wallpapers/\(scene.rawValue)-\(size).heic")
            if let image = decode(url, index: index) { return image }
        }
        let preview = bundleURL.appendingPathComponent(
            "Contents/Resources/Wallpapers/\(scene.rawValue)-\(time.rawValue).jpg")
        return decode(preview, index: 0)
    }

    private static func decode(_ url: URL, index: Int) -> CGImage? {
        let options = [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
        guard !Task.isCancelled,
            let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            index < CGImageSourceGetCount(source), !Task.isCancelled,
            let image = CGImageSourceCreateImageAtIndex(source, index, options),
            CGImageSourceGetStatusAtIndex(source, index) == .statusComplete,
            !Task.isCancelled
        else { return nil }
        return image
    }
}
