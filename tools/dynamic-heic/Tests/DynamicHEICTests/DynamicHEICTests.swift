import CoreGraphics
import DynamicHEIC
import Foundation
import ImageIO
import UniformTypeIdentifiers
import XCTest

final class DynamicHEICTests: XCTestCase {
    private func makeTempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("dynamic-heic-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    private func writeP3PNG(
        to url: URL, width: Int, height: Int,
        start: [CGFloat] = [0.9, 0.5, 0.2, 1], end: [CGFloat] = [0.2, 0.3, 0.7, 1]
    ) throws {
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue
        let ctx = try XCTUnwrap(CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 16,
            bytesPerRow: 0, space: space, bitmapInfo: info
        ))
        let colors = [try XCTUnwrap(CGColor(colorSpace: space, components: start)),
                      try XCTUnwrap(CGColor(colorSpace: space, components: end))] as CFArray
        let gradient = try XCTUnwrap(CGGradient(colorsSpace: space, colors: colors, locations: [0, 1]))
        ctx.drawLinearGradient(gradient, start: .zero, end: CGPoint(x: width, y: height), options: [])

        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(dest, try XCTUnwrap(ctx.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
    }

    func testRoundTripTenBitDisplayP3H24() throws {
        let dir = try makeTempDir()
        let specs: [(String, String, [CGFloat], [CGFloat])] = [
            ("midnight.png", "00:00", [0.05, 0.08, 0.22, 1], [0.01, 0.02, 0.08, 1]),
            ("dawn.png", "06:30", [0.95, 0.55, 0.25, 1], [0.35, 0.25, 0.55, 1]),
            ("day.png", "12:00", [0.20, 0.65, 0.98, 1], [0.75, 0.90, 1.00, 1]),
            ("night.png", "23:59", [0.90, 0.30, 0.35, 1], [0.20, 0.15, 0.40, 1]),
        ]
        for (name, _, start, end) in specs {
            try writeP3PNG(to: dir.appendingPathComponent(name), width: 64, height: 40, start: start, end: end)
        }

        let manifestURL = dir.appendingPathComponent("manifest.json")
        let outputURL = dir.appendingPathComponent("out.heic")
        let manifest = Manifest(frames: specs.map { .init(image: $0.0, time: $0.1) }, light: 2, dark: 0)
        try JSONEncoder().encode(manifest).write(to: manifestURL)
        try DynamicHEIC.write(manifestAt: manifestURL, to: outputURL)

        let expectedTimes = [0.0, 390.0 / 1440.0, 720.0 / 1440.0, 1439.0 / 1440.0]
        let info = try DynamicHEIC.read(outputURL)
        XCTAssertEqual(info.frames.count, 4)
        for frame in info.frames {
            XCTAssertEqual([frame.width, frame.height, frame.bitDepth], [64, 40, 10])
            XCTAssertEqual(frame.colorSpaceName, "Display P3")
        }
        XCTAssertEqual(info.metadata, .h24(H24Metadata(
            ap: Appearance(l: 2, d: 0),
            ti: expectedTimes.enumerated().map { H24Metadata.Entry(i: $0, t: $1) }
        )))

        // Confirm raw binary plist types (int i/l/d, real t), namespace URI, and frame-0-only XMP.
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(outputURL as CFURL, nil))
        for i in 0..<4 {
            let img = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, i, nil))
            XCTAssertEqual(img.bitsPerComponent, 10)
            XCTAssertEqual(img.colorSpace?.name, CGColorSpace.displayP3)
            if i > 0 {
                let meta = CGImageSourceCopyMetadataAtIndex(source, i, nil)
                XCTAssertNil(meta.flatMap { CGImageMetadataCopyTagWithPath($0, nil, "apple_desktop:h24" as CFString) })
            }
        }
        let meta0 = try XCTUnwrap(CGImageSourceCopyMetadataAtIndex(source, 0, nil))
        let tag = try XCTUnwrap(CGImageMetadataCopyTagWithPath(meta0, nil, "apple_desktop:h24" as CFString))
        XCTAssertEqual(CGImageMetadataTagCopyNamespace(tag) as String?, "http://ns.apple.com/namespace/1.0/")
        let b64 = try XCTUnwrap(CGImageMetadataTagCopyValue(tag) as? String)
        var format = PropertyListSerialization.PropertyListFormat.xml
        let dict = try XCTUnwrap(PropertyListSerialization.propertyList(
            from: try XCTUnwrap(Data(base64Encoded: b64)), format: &format
        ) as? [String: Any])
        XCTAssertEqual(format, .binary)

        let ap = try XCTUnwrap(dict["ap"] as? [String: NSNumber])
        let l = try XCTUnwrap(ap["l"]), d = try XCTUnwrap(ap["d"])
        XCTAssertFalse(CFNumberIsFloatType(l)); XCTAssertEqual(l.intValue, 2)
        XCTAssertFalse(CFNumberIsFloatType(d)); XCTAssertEqual(d.intValue, 0)

        let ti = try XCTUnwrap(dict["ti"] as? [[String: NSNumber]])
        XCTAssertEqual(ti.count, 4)
        for (idx, entry) in ti.enumerated() {
            let iNum = try XCTUnwrap(entry["i"]), tNum = try XCTUnwrap(entry["t"])
            XCTAssertFalse(CFNumberIsFloatType(iNum)); XCTAssertEqual(iNum.intValue, idx)
            XCTAssertTrue(CFNumberIsFloatType(tNum)); XCTAssertEqual(tNum.doubleValue, expectedTimes[idx], accuracy: 1e-12)
        }
    }

    func testValidationErrors() throws {
        let dir = try makeTempDir()
        try writeP3PNG(to: dir.appendingPathComponent("a.png"), width: 64, height: 40)
        try writeP3PNG(to: dir.appendingPathComponent("b.png"), width: 64, height: 40)
        try writeP3PNG(to: dir.appendingPathComponent("small.png"), width: 32, height: 20)
        try Data("not an image".utf8).write(to: dir.appendingPathComponent("corrupt.png"))

        let pair = [Manifest.Frame(image: "a.png", time: "08:00"), Manifest.Frame(image: "b.png", time: "20:00")]
        let cases: [(Manifest, String)] = [
            (Manifest(frames: [], light: 0, dark: 0), "at least one frame"),
            (Manifest(frames: [.init(image: "", time: "08:00")], light: 0, dark: 0), "could not be read"),
            (Manifest(frames: [.init(image: "missing.png", time: "08:00")], light: 0, dark: 0), "could not be read"),
            (Manifest(frames: [.init(image: "corrupt.png", time: "08:00")], light: 0, dark: 0), "could not be read"),
            (Manifest(frames: [.init(image: "a.png", time: "12:00"), .init(image: "b.png", time: "12:00")], light: 0, dark: 1), "strictly after"),
            (Manifest(frames: [.init(image: "a.png", time: "14:00"), .init(image: "b.png", time: "12:00")], light: 0, dark: 1), "strictly after"),
            (Manifest(frames: pair, light: -1, dark: 0), "'light'"),
            (Manifest(frames: pair, light: 2, dark: 0), "'light'"),
            (Manifest(frames: pair, light: 0, dark: -1), "'dark'"),
            (Manifest(frames: pair, light: 0, dark: 2), "'dark'"),
            (Manifest(frames: [.init(image: "a.png", time: "08:00"), .init(image: "small.png", time: "20:00")], light: 0, dark: 1), "32x20"),
        ] + ["24:00", "12:60", "6:30", "-01:00", "12:00:00", "noon", "", "12:0a"].map {
            (Manifest(frames: [.init(image: "a.png", time: $0)], light: 0, dark: 0), "invalid time")
        }

        let outputURL = dir.appendingPathComponent("out.heic")
        for (manifest, expected) in cases {
            XCTAssertThrowsError(try DynamicHEIC.write(manifest: manifest, baseDirectory: dir, to: outputURL)) { error in
                XCTAssertTrue(error.localizedDescription.contains(expected), "Got: \(error.localizedDescription)")
            }
            XCTAssertFalse(FileManager.default.fileExists(atPath: outputURL.path))
        }
        XCTAssertThrowsError(try DynamicHEIC.write(manifestAt: dir.appendingPathComponent("corrupt.png"), to: outputURL))
    }

    func testReaderDecodesSonomaWallpaper() throws {
        let sonomaURL = URL(fileURLWithPath: "/System/Library/Desktop Pictures/Sonoma.heic")
        guard FileManager.default.fileExists(atPath: sonomaURL.path) else {
            throw XCTSkip("System wallpaper missing at \(sonomaURL.path)")
        }
        let info = try DynamicHEIC.read(sonomaURL)
        XCTAssertEqual(info.frames.count, 2)
        XCTAssertEqual(info.frames[0].colorSpaceName, "Display P3")
        XCTAssertEqual(info.metadata, .apr(Appearance(l: 0, d: 1)))
    }

    func testCLISmoke() throws {
        let cliURL = Bundle(for: Self.self).bundleURL.deletingLastPathComponent().appendingPathComponent("dynamic-heic")
        guard FileManager.default.isExecutableFile(atPath: cliURL.path) else {
            throw XCTSkip("dynamic-heic executable not found next to test bundle")
        }
        let dir = try makeTempDir()
        try writeP3PNG(to: dir.appendingPathComponent("day.png"), width: 32, height: 20)
        try writeP3PNG(to: dir.appendingPathComponent("night.png"), width: 32, height: 20)

        let manifestURL = dir.appendingPathComponent("manifest.json")
        let outputURL = dir.appendingPathComponent("out.heic")
        try JSONEncoder().encode(Manifest(
            frames: [.init(image: "day.png", time: "07:00"), .init(image: "night.png", time: "19:30")],
            light: 0, dark: 1
        )).write(to: manifestURL)

        func unexpectedStderr(_ stderr: String) -> [String] {
            // macOS virtual machines print IOServiceMatching diagnostics during image conversion.
            var lines: [String] = []
            stderr.enumerateLines { line, _ in
                if !line.hasPrefix("IOServiceMatching") { lines.append(line) }
            }
            return lines
        }

        let ok = try runCLI(cliURL, args: [manifestURL.path, outputURL.path])
        XCTAssertEqual(ok.status, 0, ok.stderr)
        XCTAssertTrue(unexpectedStderr(ok.stderr).isEmpty, ok.stderr)
        let info = try DynamicHEIC.read(outputURL)
        XCTAssertEqual(info.frames.count, 2)
        XCTAssertEqual(info.frames[0].bitDepth, 10)
        XCTAssertEqual(info.frames[0].colorSpaceName, "Display P3")

        let badURL = dir.appendingPathComponent("bad.json")
        try JSONEncoder().encode(Manifest(frames: [], light: 0, dark: 0)).write(to: badURL)
        let fail = try runCLI(cliURL, args: [badURL.path, dir.appendingPathComponent("fail.heic").path])
        XCTAssertNotEqual(fail.status, 0)
        XCTAssertTrue(fail.stderr.contains("at least one frame"), fail.stderr)

        // Exercise the `export` subcommand on a synthetic winter directory.
        let winterDir = dir.appendingPathComponent("winter", isDirectory: true)
        let sceneDir = winterDir.appendingPathComponent("aurora-fjord", isDirectory: true)
        try FileManager.default.createDirectory(at: sceneDir, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: outputURL, to: sceneDir.appendingPathComponent("16x9.heic"))
        let winterManifest = """
        {"season":"winter","scenes":[{"id":"aurora-fjord","files":{"landscape":"aurora-fjord/16x9.heic","previewDay":"aurora-fjord/preview-day.jpg"}}]}
        """
        try Data(winterManifest.utf8).write(to: winterDir.appendingPathComponent("manifest.json"))
        let exportOut = dir.appendingPathComponent("exported", isDirectory: true)
        let exported = try runCLI(cliURL, args: ["export", winterDir.path, exportOut.path, "--quality", "0.9"])
        XCTAssertEqual(exported.status, 0, exported.stderr)
        XCTAssertTrue(unexpectedStderr(exported.stderr).isEmpty, exported.stderr)
        XCTAssertTrue(FileManager.default.fileExists(atPath: exportOut.appendingPathComponent("aurora-fjord-32x20.json").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: exportOut.appendingPathComponent("aurora-fjord-32x20-0.jpg").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: exportOut.appendingPathComponent("aurora-fjord-32x20-1.jpg").path))
    }

    func testExportFramesConvertsDisplayP3ToSRGBJPEGAndWritesSchedule() throws {
        let dir = try makeTempDir()
        let specs: [(String, String, [CGFloat], [CGFloat])] = [
            ("dawn.png", "06:30", [0.95, 0.55, 0.25, 1], [0.35, 0.25, 0.55, 1]),
            ("day.png", "12:00", [0.20, 0.65, 0.98, 1], [0.75, 0.90, 1.00, 1]),
            ("dusk.png", "17:30", [0.90, 0.30, 0.35, 1], [0.20, 0.15, 0.40, 1]),
            ("night.png", "22:00", [0.05, 0.08, 0.22, 1], [0.01, 0.02, 0.08, 1]),
        ]
        for (name, _, start, end) in specs {
            try writeP3PNG(to: dir.appendingPathComponent(name), width: 64, height: 40, start: start, end: end)
        }
        let heicURL = dir.appendingPathComponent("16x10.heic")
        let manifest = Manifest(frames: specs.map { .init(image: $0.0, time: $0.1) }, light: 1, dark: 3)
        try DynamicHEIC.write(manifest: manifest, baseDirectory: dir, to: heicURL)

        let outDir = dir.appendingPathComponent("out", isDirectory: true)
        let result = try DynamicHEIC.exportFrames(from: heicURL, scene: "aurora-fjord", to: outDir, quality: 0.92)
        XCTAssertEqual(result.scene, "aurora-fjord")
        XCTAssertEqual([result.width, result.height], [64, 40])
        XCTAssertEqual(result.frameURLs.count, 4)

        let schedule = try JSONDecoder().decode(ExportedSchedule.self, from: Data(contentsOf: result.scheduleURL))
        XCTAssertEqual(schedule, ExportedSchedule(
            scene: "aurora-fjord",
            width: 64,
            height: 40,
            frames: [
                .init(file: "aurora-fjord-64x40-0.jpg", from: "06:30"),
                .init(file: "aurora-fjord-64x40-1.jpg", from: "12:00"),
                .init(file: "aurora-fjord-64x40-2.jpg", from: "17:30"),
                .init(file: "aurora-fjord-64x40-3.jpg", from: "22:00"),
            ]
        ))

        for url in result.frameURLs {
            let source = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil))
            XCTAssertEqual(CGImageSourceGetType(source) as String?, UTType.jpeg.identifier)
            XCTAssertEqual(CGImageSourceGetCount(source), 1)
            let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
            XCTAssertEqual([image.width, image.height], [64, 40])
            XCTAssertEqual(image.bitsPerComponent, 8)
            XCTAssertEqual(image.colorSpace?.name, CGColorSpace.sRGB)
        }
    }

    private func runCLI(_ executableURL: URL, args: [String]) throws -> (status: Int32, stderr: String) {
        let process = Process()
        process.executableURL = executableURL
        process.arguments = args
        let errPipe = Pipe()
        process.standardOutput = Pipe()
        process.standardError = errPipe
        try process.run()
        process.waitUntilExit()
        let stderr = String(data: errPipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
        return (process.terminationStatus, stderr)
    }
}
