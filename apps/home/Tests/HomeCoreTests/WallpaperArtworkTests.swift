import CryptoKit
import Foundation
import ImageIO
import XCTest

@testable import HomeCore

@MainActor
final class WallpaperArtworkTests: XCTestCase {
    private let assets = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appendingPathComponent("../../../../assets/art/wallpapers/winter/aurora-fjord")
        .standardizedFileURL

    private func digest(_ image: CGImage) throws -> SHA256.Digest {
        let pixels = try XCTUnwrap(image.dataProvider?.data) as Data
        return SHA256.hash(data: pixels)
    }

    func testArtworkAndFallbacks() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let contents = root.appendingPathComponent("Mistle.app/Contents")
        let home = contents.appendingPathComponent("Helpers/Home.app")
        let originals = contents.appendingPathComponent("Resources/Wallpapers")
        let previews = home.appendingPathComponent("Contents/Resources/Wallpapers")
        for directory in [originals, previews] {
            try files.createDirectory(at: directory, withIntermediateDirectories: true)
        }

        let missing = await WallpaperArtwork.load(.auroraFjord, time: .day, bundleURL: home)
        XCTAssertNil(missing)
        let heic = originals.appendingPathComponent("aurora-fjord-3840x2160.heic")
        for time in PreviewTime.allCases {
            try files.copyItem(at: assets.appendingPathComponent("preview-\(time.rawValue).jpg"),
                to: previews.appendingPathComponent("aurora-fjord-\(time.rawValue).jpg"))
        }
        try files.copyItem(at: assets.appendingPathComponent("16x9.heic"), to: heic)

        let tall = originals.appendingPathComponent("aurora-fjord-3840x2400.heic")
        try files.copyItem(at: assets.appendingPathComponent("16x10.heic"), to: tall)

        let wide = originals.appendingPathComponent("aurora-fjord-5120x2160.heic")
        try files.copyItem(at: assets.appendingPathComponent("21x9.heic"), to: wide)
        let panorama = await WallpaperArtwork.load(.auroraFjord, time: .night, aspect: 3440 / 1440, bundleURL: home)
        XCTAssertEqual(panorama?.width, 5120)
        XCTAssertEqual(panorama?.height, 2160)
        try files.removeItem(at: wide)
        let landscape = await WallpaperArtwork.load(.auroraFjord, time: .night, aspect: 3440 / 1440, bundleURL: home)
        XCTAssertEqual(landscape?.width, 3840)
        XCTAssertEqual(landscape?.height, 2160)

        let options = [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
        let cancelled = Task {
            await WallpaperArtwork.load(.auroraFjord, time: .day, bundleURL: home)
        }
        cancelled.cancel()
        let result = await cancelled.value
        XCTAssertNil(result)

        var frames = Set<SHA256.Digest>()
        for (time, index) in [(PreviewTime.day, 1), (.night, 3)] {
            let loaded = await WallpaperArtwork.load(.auroraFjord, time: time, bundleURL: home)
            let image = try XCTUnwrap(loaded)
            XCTAssertEqual(image.width, 3840)
            XCTAssertEqual(image.height, 2160)
            XCTAssertEqual(image.bitsPerComponent, 10)
            XCTAssertEqual(image.colorSpace?.name, CGColorSpace.displayP3)
            let source = try XCTUnwrap(CGImageSourceCreateWithURL(heic as CFURL, nil))
            let expected = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, index, options))
            let actual = try digest(image)
            XCTAssertEqual(actual, try digest(expected))
            XCTAssertTrue(frames.insert(actual).inserted)
        }

        let source = try XCTUnwrap(CGImageSourceCreateWithURL(tall as CFURL, nil))
        for (time, index, aspect) in [(PreviewTime.day, 1, CGFloat(16) / 10), (.night, 3, 1512 / 982)] {
            let loaded = await WallpaperArtwork.load(.auroraFjord, time: time, aspect: aspect, bundleURL: home)
            let expected = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, index, options))
            let image = try XCTUnwrap(loaded)
            XCTAssertEqual(image.width, 3840)
            XCTAssertEqual(image.height, 2400)
            XCTAssertEqual(try digest(image), try digest(expected))
        }

        try files.removeItem(at: tall)
        let fallback = await WallpaperArtwork.load(.auroraFjord, time: .day, aspect: 1.6, bundleURL: home)
        XCTAssertEqual(try XCTUnwrap(fallback).height, 2160)
        try Data("broken".utf8).write(to: tall)
        let recovered = await WallpaperArtwork.load(.auroraFjord, time: .night, aspect: 1.6, bundleURL: home)
        XCTAssertEqual(try XCTUnwrap(recovered).height, 2160)

        try files.removeItem(at: heic)
        for time in [PreviewTime.day, .night] {
            if time == .night { try Data("broken".utf8).write(to: heic) }
            let loaded = await WallpaperArtwork.load(.auroraFjord, time: time, aspect: 1.6, bundleURL: home)
            let image = try XCTUnwrap(loaded)
            XCTAssertEqual(image.width, 1600)
            XCTAssertEqual(image.height, 900)
            // Compare with the staged snapshot even if the artist exports a new preview mid-test.
            let url = previews.appendingPathComponent("aurora-fjord-\(time.rawValue).jpg")
            let source = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil))
            let expected = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, options))
            XCTAssertEqual(try digest(image), try digest(expected))
        }
    }
}
