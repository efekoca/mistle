import AVFoundation
import SwiftUI
import UniformTypeIdentifiers
import XCTest

@testable import HomeCore

extension PictureTests {
    private var postcardState: AgentState {
        var state = Self.galleryState
        var tree = TreeDesign()
        tree.enabled = true
        tree.lights = .color
        var layouts = TreeDesign.Layouts()
        layouts.select(.hearth, in: &tree)
        state.tree = tree
        var gifts = TreeGifts()
        gifts.items.append(.init(style: .sapphire, x: 84))
        state.treeGifts = gifts
        state.snowman = [32, 24, 18]
        state.snowmanStyle = .topHat
        state.flakeMode = .subtle
        state.flakeSize = .small
        return state
    }

    private func loadCard(_ state: AgentState, time: PreviewTime = .night) async throws -> PostcardScene {
        let files = FileManager.default
        let root = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let contents = root.appendingPathComponent("Mistle.app/Contents")
        let wallpapers = contents.appendingPathComponent("Resources/Wallpapers")
        try files.createDirectory(at: wallpapers, withIntermediateDirectories: true)
        let scene = try XCTUnwrap(state.selectedScene)
        let source = Self.stills.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("assets/art/wallpapers/winter/\(scene.id)/16x9.heic")
        try files.createSymbolicLink(at: wallpapers.appendingPathComponent("\(scene.id)-3840x2160.heic"),
                                     withDestinationURL: source)
        return try await Postcard(state, time: time).load(wallpaperBundleURL: contents.appendingPathComponent("Helpers/Home.app"))
    }

    private func still(_ name: String) throws -> URL {
        try FileManager.default.createDirectory(at: Self.stills, withIntermediateDirectories: true)
        return Self.stills.appendingPathComponent("home_postcard_\(name).png")
    }

    private func saveFrame(_ image: CGImage, _ name: String) throws {
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(
            still(name) as CFURL, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }

    private func pixels(_ image: CGImage) throws -> Data {
        try XCTUnwrap(image.dataProvider?.data) as Data
    }

    func testPostcardPackagedArtworkNeverFallsBackToSourceFiles() throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let names = ["Tree.png", "Gifts.png", "Snowman.png", "flakes.svg", "flakes.json"]
        for available in [false, true] {
            let home = root.appendingPathComponent(available ? "Complete.app" : "Missing.app")
            let resources = home.appendingPathComponent("Contents/Resources")
            try files.createDirectory(at: resources, withIntermediateDirectories: true)
            if available {
                for name in names {
                    let original = try XCTUnwrap(HomeArtwork.url(name))
                    try files.copyItem(at: original, to: resources.appendingPathComponent(name))
                }
            }
            let bundle = try XCTUnwrap(Bundle(url: home))
            for name in names {
                let expected = available ? resources.appendingPathComponent(name) : nil
                XCTAssertEqual(HomeArtwork.url(name, in: bundle), expected)
            }
        }
    }

    func testPostcardLightPrivacyAndMissingScene() async throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 3 * 3600))
        for (minute, time) in [(389, PreviewTime.night), (390, .day), (1049, .day), (1050, .night)] {
            let date = Date(timeIntervalSince1970: Double((minute - 180) * 60))
            XCTAssertEqual(Postcard.light(at: date, calendar: calendar), time)
        }

        var state = postcardState
        let card = Postcard(state, time: .day)
        XCTAssertFalse(state.wallpaper)
        state.wallpaper = true
        state.screens = [Screen(key: "/private/path", name: "Sensitive name", on: true)]
        state.wallpaperBlocker = "Secret"
        state.status = "Confidential"
        XCTAssertEqual(Postcard(state, time: .day), card)
        state.wallpaperScene = "../../private/path"
        XCTAssertNil(Postcard(state, time: .day).scene)
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        do {
            _ = try await card.load(wallpaperBundleURL: missing)
            XCTFail("Export should be unavailable without the selected scene")
        } catch PostcardError.artwork(let name) {
            XCTAssertEqual(name, "scene")
        }
    }

    func testPackedSnowballOutlines() throws {
        XCTAssertEqual(PostcardBall.reliefScale(8), 3.25)
        XCTAssertEqual(PostcardBall.reliefScale(20), 1 + 2.25 * pow(10.0 / 22, 2), accuracy: 1e-12)
        XCTAssertEqual(PostcardBall.reliefScale(22), 1 + 1.125 * pow(8.0 / 22, 2), accuracy: 1e-12)
        XCTAssertEqual(PostcardBall.reliefScale(24), 1)
        XCTAssertEqual(PostcardBall.reliefScale(60), 1)
        for radius in [8.0, 12, 20, 24, 60] {
            let path = PostcardBall.outline(radius: radius, index: 0, top: false)
            XCTAssertEqual(path, PostcardBall.outline(radius: radius, index: 0, top: false))
            XCTAssertNotEqual(path, PostcardBall.outline(radius: radius, index: 1, top: false))
            XCTAssertEqual(path.boundingBoxOfPath.maxY, 1, accuracy: 0.001)
            XCTAssertGreaterThan(path.boundingBoxOfPath.width, 1.8)
            XCTAssertNotEqual(path.boundingBoxOfPath.width, path.boundingBoxOfPath.height)
        }

        let outfit = try XCTUnwrap(HomeArtwork.atlas("Snowman.png", width: 960, height: 576))
        for scale in [1, 2] {
            let context = try XCTUnwrap(CGContext(
                data: nil, width: 640 * scale, height: 270 * scale, bitsPerComponent: 8, bytesPerRow: 0,
                space: PostcardRenderer.space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.translateBy(x: 0, y: CGFloat(context.height))
            context.scaleBy(x: CGFloat(scale), y: -CGFloat(scale))
            context.setFillColor(CGColor(red: 0.09, green: 0.22, blue: 0.44, alpha: 1))
            context.fill(CGRect(x: 0, y: 0, width: 640, height: 270))
            let stacks: [[Double]] = [[50, 36, 24], [20, 12], [18.5, 12.25, 8], [32, 24, 18]]
            for (i, radii) in stacks.enumerated() {
                let style: SnowmanStyle = i == 3 ? .topHat : .plain
                try PostcardScene.drawStack(in: context, x: CGFloat(80 + 160 * i), ground: 244, radii: radii,
                                            style: style, outfit: style == .plain ? nil : outfit)
            }
            try saveFrame(XCTUnwrap(context.makeImage()), "snowmen_\(scale)x")
        }
    }

    func testPostcardLoopAndPictures() async throws {
        let scene = try await loadCard(postcardState)
        XCTAssertEqual(scene.background.width, 3840)
        for aspect in PostcardAspect.allCases {
            let renderer = try PostcardRenderer(scene, aspect: aspect)
            let start = try pixels(renderer.frame())
            XCTAssertEqual(start, try pixels(renderer.frame(at: 6)))
            XCTAssertNotEqual(start, try pixels(renderer.frame(at: 1 / 30)))
            XCTAssertNotEqual(start, try pixels(renderer.frame(at: 179 / 30)))
            let url = try still("picture_\(aspect)")
            let png = try await PostcardExport(scene: scene, aspect: aspect).picture(to: PostcardDestination(chosen: url))
            XCTAssertEqual(png, try Data(contentsOf: url))
            let source = try XCTUnwrap(CGImageSourceCreateWithData(png as CFData, nil))
            let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
            XCTAssertEqual(image.width, aspect == .landscape ? 2560 : 1440)
            XCTAssertEqual(image.height, aspect == .landscape ? 1440 : 2560)
            XCTAssertEqual(image.colorSpace?.name, CGColorSpace.displayP3)
        }
    }

    func testGiftLayersInPicturesAndClipFrames() async throws {
        var state = postcardState
        let custom = try await loadCard(state)
        let renderer = try PostcardRenderer(custom, aspect: .landscape, preview: true)
        try saveFrame(renderer.frame(), "gifts")
        func render(_ time: Double) throws -> Data {
            let scene = try PostcardScene(Postcard(state, time: .night), background: custom.background)
            return try pixels(PostcardRenderer(scene, aspect: .landscape, preview: true).frame(at: time))
        }
        for time in [0.0, 2.5] {
            let edited = try pixels(renderer.frame(at: time))
            state.treeGifts = nil
            let legacy = try render(time)
            state.treeGifts = TreeGifts()
            XCTAssertEqual(legacy, try render(time))
            XCTAssertNotEqual(edited, legacy)
            state.treeGifts?.enabled = false
            let hidden = try render(time)
            XCTAssertNotEqual(hidden, legacy)
            state.treeGifts?.enabled = true
            state.treeGifts?.items = []
            XCTAssertEqual(hidden, try render(time))
            state.tree?.plain = true
            let plain = try render(time)
            state.treeGifts = custom.card.gifts
            XCTAssertEqual(plain, try render(time))
            state.tree?.plain = false
        }
    }

    func testWideGiftsFitInPortraitWithASnowman() async throws {
        var state = postcardState
        state.treeSize = 150
        state.treeGifts?.items = [.init(style: .mint, x: -12), .init(style: .mint, x: 142)]
        let scene = try await loadCard(state)
        let renderer = try PostcardRenderer(scene, aspect: .portrait, preview: true)
        let image = try renderer.frame()
        try saveFrame(image, "gifts_portrait")
        let row = image.height * 9 / 10
        let data = try pixels(image)
        // Sample the broad mint faces on either side of the trunk, clear of the red ribbons.
        for x in [12, 27, 141, 156] {
            let offset = row * image.bytesPerRow + 4 * x
            let green = Int(data[offset + 1])
            XCTAssertGreaterThan(green, Int(data[offset + 2]) + 32, "x = \(x)")
            XCTAssertGreaterThan(green, Int(data[offset]), "x = \(x)")
        }
    }

    func testPostcardContents() async throws {
        var state = postcardState
        state.wallpaperScene = WinterScene.pineValley.id
        state.snowman = nil
        state.tree?.enabled = false
        state.flakeMode = .natural
        state.density = "Very light"
        let empty = try await loadCard(state, time: .day)
        let background = empty.background
        func frame() throws -> CGImage {
            let scene = try PostcardScene(Postcard(state, time: .day), background: background)
            return try PostcardRenderer(scene, aspect: .landscape, preview: true).frame()
        }
        let bare = try frame()
        try saveFrame(PostcardRenderer(empty, aspect: .landscape).frame(), "scene_only")
        let sky = try pixels(bare)
        XCTAssertFalse(state.wallpaper)
        XCTAssertNil(empty.outfit)
        XCTAssertNil(empty.card.tree)
        XCTAssertTrue(empty.card.balls.isEmpty)
        state.snowmanStyle = .beanie
        state.tree?.place(6, at: 5)
        XCTAssertEqual(sky, try pixels(frame()))

        state.tree?.enabled = true
        state.tree?.plain = true
        let treeOnly = try PostcardScene(Postcard(state, time: .day), background: background)
        try saveFrame(PostcardRenderer(treeOnly, aspect: .portrait).frame(), "plain_tree")
        let plain = try pixels(frame())
        XCTAssertNotEqual(sky, plain)
        state.tree?.star = false
        state.tree?.lights = .off
        state.tree?.clear()
        XCTAssertEqual(plain, try pixels(frame()))
        state.tree?.snow = false
        let uncovered = try pixels(frame())
        XCTAssertNotEqual(plain, uncovered)
        state.tree?.plain = false
        XCTAssertNotEqual(uncovered, try pixels(frame()))
        state.tree?.enabled = false
        state.snowman = [26, 19]
        let beanie = try pixels(frame())
        XCTAssertNotEqual(sky, beanie)
        state.snowmanStyle = .plain
        XCTAssertNotEqual(beanie, try pixels(frame()))
        state.snowman = [26, 11]
        state.snowmanStyle = .beanie
        XCTAssertNotEqual(beanie, try pixels(frame()))
        state.snowman = [26, 19]
        state.density = "Very heavy"
        let dense = try pixels(frame())
        XCTAssertNotEqual(dense, beanie)
        state.wind = "Blizzard"
        XCTAssertNotEqual(dense, try pixels(frame()))
        state.flakeMode = .rich
        let small = try pixels(frame())
        state.flakeSize = .medium
        XCTAssertNotEqual(small, try pixels(frame()))
        let heavy = try PostcardScene(Postcard(state, time: .day), background: background)
        let renderer = try PostcardRenderer(heavy, aspect: .landscape)
        let first = try renderer.frame()
        XCTAssertEqual(try pixels(first), try pixels(renderer.frame(at: 6)))
        try saveFrame(first, "heavy")
    }

    func testPostcardClips() async throws {
        var state = postcardState
        state.snowman = [28, 20]
        state.snowmanStyle = .beanie
        state.flakeMode = .rich
        state.flakeSize = .medium
        state.wallpaperScene = WinterScene.alpineVillage.id
        let scene = try await loadCard(state, time: .day)
        for aspect in PostcardAspect.allCases {
            let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).mov")
            defer { try? FileManager.default.removeItem(at: file) }
            if aspect == .portrait { try Data("previous movie".utf8).write(to: file) }
            try await PostcardExport(scene: scene, aspect: aspect).clip(to: PostcardDestination(chosen: file))
            let asset = AVURLAsset(url: file)
            let duration = try await asset.load(.duration)
            XCTAssertEqual(duration.seconds, 6)
            let tracks = try await asset.load(.tracks)
            XCTAssertEqual(tracks.map(\.mediaType), [.video])
            let track = try XCTUnwrap(tracks.first)
            let formats = try await track.load(.formatDescriptions)
            let format = try XCTUnwrap(formats.first)
            XCTAssertEqual(CMFormatDescriptionGetMediaSubType(format), kCMVideoCodecType_H264)
            let primaries = CMFormatDescriptionGetExtension(format, extensionKey: kCMFormatDescriptionExtension_ColorPrimaries)
            XCTAssertEqual(primaries as? String, AVVideoColorPrimaries_P3_D65)
            let (size, fps) = try await track.load(.naturalSize, .nominalFrameRate)
            XCTAssertEqual(size, CGSize(width: aspect.width, height: aspect.height))
            XCTAssertEqual(fps, 30)
            let reader = try AVAssetReader(asset: asset)
            let output = AVAssetReaderTrackOutput(track: track, outputSettings: nil)
            reader.add(output)
            XCTAssertTrue(reader.startReading())
            var count = 0
            while let sample = output.copyNextSampleBuffer() { count += sample.numSamples }
            XCTAssertEqual(reader.status, .completed)
            XCTAssertEqual(count, 180)
            let generator = AVAssetImageGenerator(asset: asset)
            let sample = try await generator.image(at: CMTime(value: 3, timescale: 1))
            try saveFrame(sample.image, "clip_\(aspect)")
        }
    }

    func testPostcardCancelledClipPreservesDestination() async throws {
        let scene = try await loadCard(postcardState)
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).mov")
        defer { try? FileManager.default.removeItem(at: file) }
        let original = Data("previous movie".utf8)
        try original.write(to: file)
        let task = Task {
            let target = PostcardDestination(chosen: file)
            try await PostcardExport(scene: scene, aspect: .landscape).clip(to: target) { fraction in
                if fraction > 0 { withUnsafeCurrentTask { $0?.cancel() } }
            }
        }
        do {
            try await task.value
            XCTFail("Cancelled encode succeeded")
        } catch is CancellationError {}
        XCTAssertEqual(try Data(contentsOf: file), original)
    }

    func testPostcardClipReplacesOnlyTheFileThePanelAskedAbout() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID())")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let (clip, url) = (folder.appendingPathComponent("clip.mov"), folder.appendingPathComponent("Winter.mov"))
        func write(_ text: String, to file: URL) throws { try Data(text.utf8).write(to: file) }
        func saved() throws -> String { String(decoding: try Data(contentsOf: url), as: UTF8.self) }
        func refuses(_ target: PostcardDestination) throws {
            try write("clip", to: clip)
            XCTAssertThrowsError(try target.receive(clip)) {
                XCTAssertEqual($0.localizedDescription, PostcardError.nameTaken.localizedDescription)
            }
        }

        let free = PostcardDestination(chosen: url)
        try write("arrived meanwhile", to: url)
        try refuses(free)
        XCTAssertEqual(try saved(), "arrived meanwhile")

        var confirmed = PostcardDestination(chosen: url)
        try write("another one, longer than the first", to: url)
        try refuses(confirmed)
        XCTAssertEqual(try saved(), "another one, longer than the first")

        confirmed = PostcardDestination(chosen: url)
        try confirmed.receive(clip)
        XCTAssertEqual(try saved(), "clip")

        confirmed = PostcardDestination(chosen: url)
        try FileManager.default.removeItem(at: url)
        try write("clip", to: clip)
        try confirmed.receive(clip)
        XCTAssertEqual(try saved(), "clip")
    }

    func testPostcardPictureKeepsAFileThatCameWhileItWasDrawn() async throws {
        let scene = try await loadCard(postcardState)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).png")
        defer { try? FileManager.default.removeItem(at: url) }
        let job = PostcardJob()
        job.start(scene, to: PostcardDestination(chosen: url))
        try Data("another picture".utf8).write(to: url)
        while job.progress != nil { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(job.message, PostcardError.nameTaken.localizedDescription)
        Language.$current.withValue(Language.Voice { "⟦\($0)⟧" }) {
            Language.turkish.speak()
            XCTAssertEqual(job.message, PostcardError.nameTaken.localizedDescription)
        }
        XCTAssertEqual(try Data(contentsOf: url), Data("another picture".utf8))

        // Home waits for it before it quits, but not for ever.
        job.start(scene, to: PostcardDestination(chosen: url))
        await job.waitForEnd(atMost: .zero)
        XCTAssertNotNil(job.task)
        await job.waitForEnd()
        XCTAssertNil(job.task)
        XCTAssertNil(job.message)
        XCTAssertNotNil(CGImageSourceCreateWithURL(url as CFURL, nil).flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
    }

    func testPostcardSection() async throws {
        let state = postcardState
        let scene = try await loadCard(state, time: Postcard.light(at: Date()))
        let job = PostcardJob()
        func render(_ name: String, _ width: CGFloat, problem: String? = nil) throws {
            let preview = try PostcardRenderer(scene, aspect: job.aspect, preview: true)
            let image = problem == nil ? try preview.frame() : nil
            let section = VStack(spacing: 12) {
                PostcardSection(state: state, job: job, scene: scene, image: image, loadError: problem)
            }
            .padding(16).frame(width: width).homeStyle()
            .environment(\.windowVisible, false)
            try draw(section, "postcard_section_\(name)", scheme: width < 400 ? .dark : .light)
        }
        try render("picture", 520)
        XCTAssertFalse(job.animatesPreview(reduceMotion: false, visible: true))
        job.progress = 0
        try render("preparing", 340)
        job.progress = nil
        job.format = .clip
        XCTAssertTrue(job.animatesPreview(reduceMotion: false, visible: true))
        XCTAssertFalse(job.animatesPreview(reduceMotion: true, visible: true))
        XCTAssertFalse(job.animatesPreview(reduceMotion: false, visible: false))
        job.aspect = .portrait
        try render("clip", 340)
        job.progress = 0.48
        try render("saving", 520)
        job.progress = nil
        try render("missing", 340, problem: PostcardError.artwork("scene").localizedDescription)
    }
}
