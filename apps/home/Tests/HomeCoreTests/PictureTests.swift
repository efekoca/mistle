import AppKit
import SwiftUI
import XCTest

@testable import HomeCore

/// Draws Home's views without a screen into target/stills.
@MainActor
final class PictureTests: XCTestCase {
    static let state = AgentState(
        densities: ["Very light", "Light", "Moderate", "Heavy", "Very heavy"],
        winds: ["Calm", "Breeze", "Windy", "Blizzard"], frameRates: [15, 20, 30, 60],
        density: "Light", wind: "Breeze", fps: 30, paused: false,
        status: "Snowing", dockSupport: .estimated, keepWindowsClean: false,
        screens: [
            Screen(key: "610-a050-0", name: "Built-in Retina Display", on: true),
            Screen(key: "4c2d-7193-4b0e1a2f", name: "LG UltraFine", on: false),
        ], previewing: false, wallpaper: false, wallpaperAvailable: true,
        launchAtLogin: false, launchAtLoginAvailable: true, powerSaving: false)

    static func addCatName(to state: inout AgentState, name: String? = nil) throws {
        let example = try XCTUnwrap(ProtocolTests.examples.first {
            (try JSONSerialization.jsonObject(with: $0) as? [String: Any])?["cat_default_name"] != nil
        })
        let agent = try Wire.decoder().decode(AgentState.self, from: example)
        state.catName = name ?? agent.catName
        state.catDefaultName = agent.catDefaultName
        state.catNameLimit = agent.catNameLimit
    }

    static let stills = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("../../target/stills").standardized

    private var prefix = ""

    func testLongerLabels() throws {
        try translatedPictures(prefix: "long_") { key in
            let expanded = key.replacing(/[A-Za-z]+/) { word in
                let extra = Int((Double(word.output.count) * 0.4).rounded())
                return String(word.output) + word.output.suffix(extra)
            }
            return "⟦" + expanded + "⟧"
        }
    }

    func testTurkish() throws {
        let file = Self.stills.appendingPathComponent("../../crates/effects-core/src/tr.json").standardized
        let words = try XCTUnwrap(Words.read(file))
        try translatedPictures(prefix: "tr_") { words[$0] ?? $0 }
    }

    private func translatedPictures(prefix: String, translate: @escaping @Sendable (String) -> String) throws {
        try Language.$current.withValue(Language.Voice(translate: translate)) {
            Language.turkish.speak()
            self.prefix = prefix
            defer { self.prefix = "" }
            try testHomeCards()
            try testTheTourPages()
            try testTree()
            try testRemovalGuidePictures()
            try testLargeWallpaperPreview()
            try testPreviewMotionControls()
            try testTheSettingsWithoutAnAgent()
            try testTheSettingsWindow()
            try largeLabels()
        }
    }

    private func largeLabels() throws {
        let tree = TreeDesign()
        for mode in [TreeEditor.Mode.ornaments, .gifts] {
            let editor = TreeEditor(draft: tree, gifts: TreeGifts(), mode: mode) { _, _ in XCTFail("Preview saved") }
            try draw(editor.environment(\.homeTextScale, 1.4), "tree_\(mode)_large")
        }
        let report = CrashReportRow(reportMs: 1_797_345_000_000) { _ in XCTFail("Preview sent a command") }
            .padding(16).frame(width: 520).homeStyle()
        try draw(report.environment(\.homeTextScale, 1.4), "report_large")
        let tour = TourView(startingAt: 2, cat: .init(name: "Maximiliana Snowpaws III", shown: true, show: {}), finish: {})
            .padding(16).frame(width: 520).homeStyle()
        try draw(tour.environment(\.homeTextScale, 1.4), "tour_cat_large")
    }

    /// The view drawn at its own size, saved as `home_<name>.png`.
    @discardableResult
    func draw(_ view: some View, _ name: String, scheme: ColorScheme = .light) throws -> CGSize {
        _ = NSApplication.shared
        let host = NSHostingView(rootView: view.environment(\.colorScheme, scheme).environment(\.displayScale, 2))
        host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        host.frame = CGRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        try FileManager.default.createDirectory(at: Self.stills, withIntermediateDirectories: true)
        let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
        try png.write(to: Self.stills.appendingPathComponent("home_\(prefix)\(name).png"))
        XCTAssertGreaterThan(host.bounds.width, 100)
        XCTAssertGreaterThan(host.bounds.height, 100)
        return host.bounds.size
    }

    private func artwork(_ scene: WinterScene) -> URL {
        Self.stills.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("assets/art/wallpapers/winter/\(scene.id)")
    }

    private func preview(_ scene: WinterScene, _ time: PreviewTime) -> URL {
        artwork(scene).appendingPathComponent("preview-\(time.rawValue).jpg")
    }

    static var galleryState: AgentState {
        var state = Self.state
        state.wallpaperScenes = WinterScene.allCases.map(\.id)
        state.wallpaperScene = WinterScene.auroraFjord.id
        state.wallpaperMotion = true
        state.wallpaperMotionScenes = state.wallpaperScenes
        state.wallpaperMotionLevel = .natural
        state.wallpaperMotionDetails = false
        return state
    }

    func testHomeIcons() throws {
        let names = ["fall", "objects", "picture", "settings", "dock", "window", "layout", "pointer",
                     "mouse", "battery", "timer", "idle", "privacy", "copy", "expand", "link", "revert",
                     "d0", "d1", "d2", "d3", "d4", "w0", "w1", "w2", "w3", "retina", "studio",
                     "tile-ball", "tile-clear", "tile-plow", "tile-hesper", "tile-cat", "eolin-on-light", "eolin-on-dark"]
        for name in names {
            for scale in 1...3 {
                let image = try XCTUnwrap(HomeIcon.image(name, scale: scale), "\(name)@\(scale)x")
                let base = try XCTUnwrap(HomeIcon.image(name, scale: 1)?.representations.first)
                let rep = try XCTUnwrap(image.representations.first)
                XCTAssertEqual(rep.pixelsWide, base.pixelsWide * scale)
                XCTAssertEqual(rep.pixelsHigh, base.pixelsHigh * scale)
            }
        }
    }

    func testCozyBox() throws {
        var state = Self.state
        state.catCoat = .ginger
        try Self.addCatName(to: &state)
        for enabled in [true, false] {
            state.catEnabled = enabled
            state.cozyBox = true
            state.catPurr = true
            state.catSize = enabled ? 150 : 100
            if !enabled { state.catName = String(repeating: "W", count: try XCTUnwrap(state.catNameLimit)) }
            let view = CatSection(state: state, send: { _ in XCTFail() })
                .padding(16).frame(width: 520).homeStyle()
            try draw(view, "cozy_box_\(enabled ? "on" : "disabled")", scheme: enabled ? .light : .dark)
        }
    }

    func testHomeCards() throws {
        for scheme in [ColorScheme.light, .dark] {
            let dark = scheme == .dark
            let time: PreviewTime = dark ? .night : .day
            var state = Self.galleryState
            state.language = Language.spoken
            state.wallpaper = true
            state.wallpaperMotionDetails = true
            state.density = "Moderate"
            state.windResting = !dark
            state.windHeld = false
            state.flakeMode = dark ? .natural : .subtle
            state.flakeSize = .small
            state.dockSupport = dark ? .estimated : .off
            state.keepWindowsClean = true
            state.windowSnow = dark ? 0 : 30
            state.updates = Updates(automatic: !dark, canCheck: true,
                                    lastCheckMs: dark ? nil : 1_797_345_000_000,
                                    availableVersion: dark ? nil : "1.2.0")
            state.launchAtLogin = !dark
            state.launchAtLoginRequiresApproval = dark
            state.wallpaperRestoreKeys = []
            state.breakMaxMinutes = 1440
            state.pausedManually = false
            state.objectLayer = .behind
            state.snowmanStyle = .topHat
            state.snowman = [32, 24]
            state.snowballs = Snowballs(loose: 1, snowmen: 1)
            state.screens = [Screen(key: "retina", name: "Built-in Retina Display", on: true,
                                    snowballs: dark ? state.snowballs : Snowballs(loose: 0, snowmen: 0))]
            if !dark {
                state.screens.append(Screen(key: "studio", name: "Studio Display", on: true, snowballs: state.snowballs))
            }
            state.memory = Memory(style: .topHat, balls: 2, wind: "Breeze", density: "Moderate",
                                  light: .evening, kept: dark)
            try Self.addCatName(to: &state, name: dark ? "Pati 🐾" : nil)
            state.catEnabled = true
            state.cozyBox = dark
            state.catPurr = dark
            state.catCoat = dark ? .grey : .ginger
            state.catSize = dark ? 200 : 100
            state.hesperRunning = dark
            state.hesperAvailable = true
            state.hesperAuto = true
            state.snowplowRunning = false
            state.snowplowAuto = false
            state.snowplowAvailable = true
            state.recipe = dark ? "MIST-7T2N-10J3-W4YH-425S" : "MIST-7J2N-10J3-W4YH-42J5"
            var tree = TreeDesign()
            var layouts = TreeDesign.Layouts()
            layouts.select(.hearth, in: &tree)
            tree.plain = dark
            tree.enabled = true
            state.tree = tree
            state.treeSize = 100
            let job = PostcardJob()
            job.format = dark ? .clip : .picture
            job.aspect = dark ? .portrait : .landscape
            let scene = try PostcardScene(Postcard(state, time: time),
                                          background: XCTUnwrap(WallpaperThumbnails.image(at: preview(.auroraFjord, time))))
            let image = try PostcardRenderer(scene, aspect: job.aspect, preview: true).frame()
            for tab in SettingsTab.allCases {
                var current = state
                if tab == .snow && dark {
                    current.paused = true
                    current.status = "Paused for a break"
                    current.breakUntilMs = 52_200_000
                    current.screens[0].pausedReason = tr("Paused for a break.")
                }
                let view = SettingsTabs(
                    state: current, problem: nil, selection: .constant(tab), version: .fallback,
                    send: { _ in XCTFail("Rendering sent a command") }, openTour: {},
                    postcard: { PostcardSection(state: $0, job: job, light: { _ in time }, scene: scene, image: image) },
                    wallpaper: { WallpaperSection(state: $0, send: $1, previewURL: self.preview, time: time) },
                    snowballScreen: dark ? "retina" : "studio"
                )
                .environment(\.timeZone, .gmt)
                .environment(\.windowVisible, false)
                .frame(width: 520)
                .fixedSize(horizontal: false, vertical: true)
                let name = "cards_\(tab.rawValue.lowercased())_\(dark ? "dark" : "light")"
                let size = try draw(view, name, scheme: scheme)
                XCTAssertEqual(size.width, 520)
                XCTAssertGreaterThan(size.height, 1000, "Expected the entire tab, including cards below the fold")
                if !dark {
                    let large = try draw(view.environment(\.homeTextScale, 1.4), name + "_large")
                    XCTAssertEqual(large.width, 520)
                    XCTAssertGreaterThan(large.height, size.height)
                }
            }
        }
    }

    func testWinterGallery() throws {
        var state = Self.galleryState
        for time in PreviewTime.allCases {
            for scene in WinterScene.allCases {
                let url = preview(scene, time)
                let image = try XCTUnwrap(WallpaperThumbnails.image(at: url))
                XCTAssertEqual(image.width, 800)
                XCTAssertEqual(image.height, 450)
                XCTAssertTrue(image === WallpaperThumbnails.image(at: url))
            }
            if time == .night {
                state.wallpaperScene = "lantern-bridge"
                state.wallpaperBlocker = "Mistle can’t reopen your current wallpaper. Choose a picture saved on this Mac in System Settings, then return here."
            }
            let gallery = VStack(spacing: 12) {
                WallpaperSection(state: state, send: { _ in XCTFail("Preview sent a command") },
                                 previewURL: preview, time: time)
            }
            .padding(16).frame(width: time == .day ? 520 : 340).homeStyle()
            try draw(gallery, "wallpaper_\(time.rawValue)")
        }
    }

    func testNarrowMotionSettings() throws {
        var state = Self.galleryState
        state.wallpaperMotionLevel = .vivid
        state.wallpaperMotionDetails = true

        func render(_ scene: WinterScene, enabled: Bool, name: String) throws {
            state.wallpaperScene = scene.id
            state.wallpaperMotion = enabled
            let gallery = VStack(spacing: 12) {
                WallpaperSection(state: state, send: { _ in XCTFail("Rendering sent a command") },
                                 previewURL: preview, time: .night)
            }
            .padding(16).frame(width: 340).homeStyle()
            try draw(gallery, "motion_\(name)")
        }

        try render(.auroraFjord, enabled: true, name: "on")
        try render(.auroraFjord, enabled: false, name: "off")
        for scene in WinterScene.allCases where scene != .auroraFjord {
            try render(scene, enabled: true, name: scene.id)
        }
        state.wallpaperMotionDetails = nil
        try render(.auroraFjord, enabled: true, name: "legacy")
    }

    func testPreviewMotionControls() throws {
        let scene = WinterScene.auroraFjord
        let image = try XCTUnwrap(WallpaperThumbnails.image(at: preview(scene, .night)))
        var state = Self.galleryState
        var motion = PreviewMotion()

        func render(width: CGFloat, name: String) throws {
            let playing = try XCTUnwrap(motion.override ?? state.sceneMotion(for: scene))
            let view = Image(decorative: image, scale: 1)
                .resizable().scaledToFill()
                .frame(width: width, height: 140)
                .clipped()
                .overlay(alignment: .bottomTrailing) {
                    PreviewMotionControls(
                        scene: scene, time: .night, state: state, playing: playing,
                        motion: .constant(motion), send: { _ in XCTFail("Preview sent a command") }
                    )
                    .padding(14)
                }
                .environment(\.colorScheme, .dark)
            try draw(view, "preview_controls_\(name)")
        }

        state.wallpaperMotion = false
        try render(width: 340, name: "stopped")
        state.wallpaperMotion = true
        motion.tryLevel(.vivid)
        motion.tryDetails(true)
        try render(width: 340, name: "narrow")
        try render(width: 540, name: "wide")
        state.wallpaperMotionDetails = nil
        try render(width: 540, name: "legacy")
    }

    func testTreeForegroundBranches() throws {
        XCTAssertEqual(TreeArtwork.foregroundBranches.count, TreeArtwork.slots.count)
        XCTAssertEqual(TreeArtwork.smallOrnaments.count, 12)
        for (i, image) in TreeArtwork.foregroundBranches.enumerated() {
            let branch = try XCTUnwrap(image, "Missing branch for slot \(i)")
            XCTAssertEqual(branch.width, 42)
            XCTAssertEqual(branch.height, 24)
            for id in 1...12 {
                let placed = try XCTUnwrap(TreeArtwork.ornament(id, at: i))
                let row = [0, 1, 4, 5, 7, 11].contains(i) ? TreeArtwork.smallOrnaments : TreeArtwork.ornaments
                XCTAssertTrue(placed === row[id - 1])
            }
        }
    }

    func testTree() throws {
        XCTAssertNotNil(TreeArtwork.atlas)
        XCTAssertEqual(TreeArtwork.slots.count, 13)
        XCTAssertEqual(TreeArtwork.base?.width, 390)
        XCTAssertEqual(TreeArtwork.gifts?.height, 120)
        XCTAssertTrue(TreeArtwork.ornaments.allSatisfy { $0?.height == 51 })
        var tree = TreeDesign()
        try draw(TreeEditor(draft: tree) { _, _ in XCTFail("Preview saved") }, "tree_empty")
        tree.lights = .color
        tree.enabled = true
        for slot in 0..<12 { tree.place(slot + 1, at: slot) }
        try draw(TreeEditor(draft: tree) { _, _ in XCTFail("Preview saved") }, "tree_editor")
        for scheme in [ColorScheme.light, .dark] {
            let theme = scheme == .light ? "light" : "dark"
            var gifts = TreeGifts()
            var size: CGSize?
            for mode in [TreeEditor.Mode.ornaments, .gifts] {
                let editor = TreeEditor(draft: tree, gifts: gifts, mode: mode) { _, _ in XCTFail("Preview saved") }
                let measured = try draw(editor, "tree_\(mode)_\(theme)", scheme: scheme)
                if let size { XCTAssertEqual(measured, size) }
                size = measured
            }
            gifts.enabled = false
            try draw(TreeEditor(draft: tree, gifts: gifts, mode: .gifts) { _, _ in XCTFail("Preview saved") },
                     "tree_hidden_\(theme)", scheme: scheme)
        }
        var six = TreeGifts()
        six.items = [-12, 23, 49, 82, 108, 142].map { .init(style: .mint, x: $0) }
        try draw(TreeEditor(draft: tree, gifts: six, mode: .gifts) { _, _ in XCTFail("Preview saved") },
                 "tree_gifts_edges")
        let section = VStack(spacing: 12) {
            TreeSection(tree: tree, treeSize: nil, paused: true) { _ in XCTFail("Preview sent a command") }
        }
        .padding(16).frame(width: 520).homeStyle()
        try draw(section, "tree_settings")
        for (width, size) in [(340, 150), (520, 100), (340, 60)] {
            let settings = VStack(spacing: 12) {
                TreeSection(tree: tree, treeSize: size, paused: true) { _ in XCTFail("Preview sent a command") }
            }
            .padding(16).frame(width: CGFloat(width)).homeStyle()
            try draw(settings, "tree_settings_\(width)_\(size)")
        }
        let decorated = tree
        tree.plain = true
        tree = try JSONDecoder().decode(TreeDesign.self, from: JSONEncoder().encode(tree))
        XCTAssertTrue(tree.plain)
        try draw(TreeEditor(draft: tree) { _, _ in XCTFail("Preview saved") }, "tree_plain")
        tree.plain = false
        XCTAssertEqual(tree, decorated)
        tree.snow = false
        tree.star = false
        tree.lights = .off
        try draw(TreeEditor(draft: tree) { _, _ in XCTFail("Preview saved") }
            .environment(\.colorScheme, .dark), "tree_dark")
    }

    func testSnowplow() throws {
        var state = Self.state
        for mode in ["idle", "running", "paused"] {
            state.snowplowAuto = mode != "idle"
            state.snowplowRunning = mode == "running"
            state.paused = mode == "paused"
            let settings = VStack(spacing: 12) {
                SnowplowSection(state: state) { _ in XCTFail("Preview sent a command") }
            }
            .padding(16).frame(width: mode == "idle" ? 520 : 340).homeStyle()
            try draw(settings, "snowplow_\(mode)")
        }
    }

    func testTheSettingsWindow() throws {
        try draw(SettingsView(agent: Agent(showing: Self.state)).frame(height: 1120), "settings")
        var state = Self.state
        state.tree = TreeDesign()
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        state.hesperRunning = false
        state.hesperAvailable = true
        state.snowplowAuto = false
        state.snowplowRunning = false
        state.snowplowAvailable = true
        try draw(
            SettingsView(agent: Agent(showing: state), showTour: true)
                .frame(height: 760),
            "settings_tour"
        )
        try draw(
            SettingsView(agent: Agent(showing: state), showTour: true)
                .frame(height: 760),
            "settings_tour_dark",
            scheme: .dark
        )
    }

    func testLargeWallpaperPreview() throws {
        var state = Self.galleryState
        state.wallpaperScene = "pine-valley"
        state.wallpaperBlocker = "Current wallpaper unavailable."
        for scene in WinterScene.allCases {
            let url = artwork(scene).appendingPathComponent("16x10.heic")
            let source = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil))
            for time in PreviewTime.allCases where time == .night || scene == .auroraFjord {
                let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, time == .day ? 1 : 3, nil))
                let preview = WallpaperPreview(
                    state: state, send: { _ in XCTFail("Preview sent a command") },
                    thumbnail: { _, _ in image }, scene: scene, time: time, width: time == .night ? 1080 : 540)
                let name = scene == .auroraFjord ? time.rawValue : "\(scene.id)_\(time.rawValue)"
                try draw(preview, "enlarged_\(name)")
            }
        }
        let bridgeUrl = artwork(.lanternBridge).appendingPathComponent("16x10.heic")
        let bridgeSource = try XCTUnwrap(CGImageSourceCreateWithURL(bridgeUrl as CFURL, nil))
        let bridgeImage = try XCTUnwrap(CGImageSourceCreateImageAtIndex(bridgeSource, 3, nil))
        for (width, label) in [(CGFloat(1080), "wide"), (820, "medium"), (540, "narrow")] {
            let large = WallpaperPreview(
                state: state, send: { _ in XCTFail("Preview sent a command") },
                thumbnail: { _, _ in bridgeImage }, scene: .lanternBridge, time: .night, width: width
            )
            .environment(\.homeTextScale, 1.4)
            try draw(large, "enlarged_large_\(label)")
        }
    }

    func testLongScreenPickerNames() throws {
        var state = Self.state
        state.screens = [
            Screen(key: "retina", name: "Built-in Retina Display", on: true, snowballs: Snowballs(loose: 1, snowmen: 0)),
            Screen(key: "external", name: "Pro Display XDR", on: true, snowballs: Snowballs(loose: 0, snowmen: 1)),
            Screen(key: "external-2", name: "Pro Display XDR", on: true, snowballs: Snowballs(loose: 0, snowmen: 0)),
        ]
        state.snowballs = Snowballs(loose: 1, snowmen: 1)
        let view = SettingsTabs(
            state: state, problem: nil, selection: .constant(.objects), version: .fallback,
            send: { _ in XCTFail("Rendering sent a command") }, openTour: {},
            snowballScreen: "retina"
        )
        .frame(width: 520, height: 360)
        try draw(view, "picker_long_normal")
        try draw(view.environment(\.homeTextScale, 1.4), "picker_long_large")
        let narrow = SettingsTabs(
            state: state, problem: nil, selection: .constant(.objects), version: .fallback,
            send: { _ in XCTFail("Rendering sent a command") }, openTour: {},
            snowballScreen: "retina"
        )
        .frame(width: 340, height: 420)
        try draw(narrow, "picker_long_narrow")
    }

    func testTheSettingsWithoutAnAgent() throws {
        try draw(VersionMismatch(agentVersion: protocolVersion + 1)
            .frame(width: 520, height: 420).homeStyle(), "version_mismatch")
        try draw(
            SettingsView(agent: Agent(path: ""))
                .frame(height: 420),
            "not_running"
        )
        try draw(
            SettingsView(agent: Agent(path: "/tmp/mistle-connecting.sock"))
                .frame(height: 420),
            "connecting"
        )
        try draw(
            SettingsView(agent: Agent(path: "/tmp/mistle-connecting.sock"))
                .frame(height: 420),
            "connecting_dark",
            scheme: .dark
        )
    }

    func testTheTourPages() throws {
        for page in 0..<TourView.count {
            let card = TourView(startingAt: page, cat: .init(name: "Kiri", shown: false, show: {}), finish: {}, exploreObjects: {})
                .padding(16)
                .frame(width: 520)
                .homeStyle()
            try draw(card, "tour_\(page)")
        }
        let shown = TourView(startingAt: 2, cat: .init(name: "Maximiliana Snowpaws III", shown: true, show: {}), finish: {})
            .padding(16)
            .frame(width: 340)
            .homeStyle()
        try draw(shown, "tour_cat_shown_narrow")
        let darkFinal = TourView(startingAt: TourView.count - 1, canExploreObjects: true, finish: {}, exploreObjects: {})
            .padding(16)
            .frame(width: 520)
            .homeStyle()
        try draw(darkFinal, "tour_last_dark", scheme: .dark)
    }
}
