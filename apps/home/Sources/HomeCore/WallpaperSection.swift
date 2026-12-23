import ImageIO
import SwiftUI

enum WinterScene: String, CaseIterable, Identifiable {
    case alpineVillage = "alpine-village"
    case pineValley = "pine-valley"
    case auroraFjord = "aurora-fjord"
    case lanternBridge = "lantern-bridge"

    var id: String { rawValue }

    var title: String {
        switch self {
        case .alpineVillage: "Alpine Village"
        case .pineValley: "Pine Valley"
        case .auroraFjord: "Aurora Fjord"
        case .lanternBridge: "Lantern Bridge"
        }
    }

    var motionDescription: String {
        switch self {
        case .alpineVillage:
            "Clouds, valley mist and chimney smoke drift at any hour. At sunset and at night, windows and streetlamps flicker."
        case .pineValley:
            "Clouds and chimney smoke drift above the glinting lake at any hour. At sunset and at night, the dock lantern shimmers on the water."
        case .auroraFjord:
            "Clouds drift and the water glints at any hour. At sunset and at night, the aurora moves and the lighthouse flashes."
        case .lanternBridge:
            "Clouds and mist drift past the peaks at any hour. At sunset and at night, lanterns flicker and their reflections ripple on the water."
        }
    }

    var detailsDescription: String {
        switch self {
        case .alpineVillage:
            "Powder snow blows off the ridge at sunset and at night."
        case .pineValley:
            "Thin mist drifts across the lake at sunset and at night."
        case .auroraFjord:
            "The lighthouse casts a golden reflection on the water at sunset and at night."
        case .lanternBridge:
            "Snowflakes glint in the lamplight at sunset and at night."
        }
    }
}

extension AgentState {
    var winterScenes: [WinterScene] {
        WinterScene.allCases.filter { wallpaperScenes?.contains($0.rawValue) == true }
    }

    var selectedScene: WinterScene? { wallpaperScene.flatMap(WinterScene.init(rawValue:)) }

    fileprivate var canApplyWallpaper: Bool {
        wallpaperAvailable && wallpaperBlocker == nil
    }

    var canToggleWallpaper: Bool { wallpaperChanging != true && (wallpaper || canApplyWallpaper) }
    var canSelectScene: Bool { wallpaperChanging != true && (!wallpaper || canApplyWallpaper) }

    func sceneMotion(for scene: WinterScene) -> Bool? {
        guard wallpaperScenes?.contains(scene.id) == true,
            wallpaperMotionScenes?.contains(scene.id) ?? (scene == .auroraFjord)
        else { return nil }
        return wallpaperMotion
    }

    var sceneMotion: Bool? { selectedScene.flatMap { sceneMotion(for: $0) } }

    private var canEditMotion: Bool { sceneMotion == true && wallpaperChanging != true }

    var canSelectMotionLevel: Bool { canEditMotion && wallpaperMotionLevel != nil }
    var canSelectMotionDetails: Bool { canEditMotion && wallpaperMotionDetails != nil }

    func selectMotionLevel(_ level: MotionLevel) -> Command? {
        guard canSelectMotionLevel, level != wallpaperMotionLevel else { return nil }
        return .setWallpaperMotionLevel(level)
    }

    func selectMotionDetails(_ on: Bool) -> Command? {
        guard canSelectMotionDetails, on != wallpaperMotionDetails else { return nil }
        return .setWallpaperMotionDetails(on)
    }

    func selectScene(_ scene: WinterScene) -> Command? {
        guard winterScenes.contains(scene), canSelectScene,
            scene.rawValue != wallpaperScene else { return nil }
        return .setWallpaperScene(scene.rawValue)
    }
}

enum PreviewTime: String, CaseIterable {
    case day, night
}

@MainActor
enum WallpaperThumbnails {
    private static let cache = NSCache<NSURL, CGImage>()

    static func image(at url: URL) -> CGImage? {
        if let image = cache.object(forKey: url as NSURL) { return image }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 800,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        cache.setObject(image, forKey: url as NSURL)
        return image
    }
}

struct WallpaperSection: View {
    let state: AgentState
    let send: (Command) -> Void
    var previewURL: (WinterScene, PreviewTime) -> URL? = { scene, time in
        Bundle.main.url(forResource: "\(scene.rawValue)-\(time.rawValue)", withExtension: "jpg",
                        subdirectory: "Wallpapers")
    }
    @State var time: PreviewTime = .day
    @State private var enlarged: WinterScene?

    var body: some View {
        Card(spacing: 4) {
            Heading("Wallpaper").padding(.bottom, 4)
            Toggle(
                "Winter Wallpaper",
                isOn: Binding(get: { state.wallpaper }, set: { send(.setWallpaper($0)) }))
            .disabled(!state.canToggleWallpaper)
            .accessibilityHint("Puts the winter wallpaper on every screen.")
            if let blocker = state.wallpaperBlocker {
                Label(blocker, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if state.wallpaper {
                Note("The wallpaper changes with the time of day. Turn it off to restore your previous pictures.")
            } else if !state.winterScenes.isEmpty && !state.canApplyWallpaper {
                Note("You can still preview and save a scene without changing your desktop.")
            } else if !state.winterScenes.isEmpty {
                Note("Choose a scene to save it. Turn on Winter Wallpaper to use it on the current desktop of each screen. If your own wallpaper moves or rotates, turning this off brings it back as a still picture.")
            } else if state.wallpaperAvailable {
                Note("Changes with the time of day. Turning it off restores your previous pictures on the current desktop.")
            } else if state.wallpaperBlocker == nil {
                Note("This build has no wallpapers yet.")
            }
        }
        if let first = state.winterScenes.first {
            preview(fallback: first)
                .sheet(item: $enlarged) { scene in
                    WallpaperPreview(state: state, send: send, thumbnail: thumbnail, scene: scene, time: time)
                }
        }
        if let scene = state.selectedScene, let motion = state.sceneMotion(for: scene) {
            motionCard(scene, motion)
        }
    }

    private func motionCard(_ scene: WinterScene, _ motion: Bool) -> some View {
        let note = "\(scene.motionDescription) Reduce Motion keeps the scene still."
        return Card(spacing: 4) {
            Toggle(isOn: Binding(get: { motion }, set: { send(.setWallpaperMotion($0)) })) {
                Heading("Scene Motion")
            }
            .accessibilityLabel("Scene Motion, \(scene.title)")
            .accessibilityHint("Turns motion on or off for all supported scenes. \(note)")
            .disabled(state.wallpaperChanging == true)
            Note(note)
            if let level = state.wallpaperMotionLevel {
                ChoiceRow(label: "Motion Level", choices: MotionLevel.allCases, title: \.title, selection: Binding(
                    get: { level }, set: { if let command = state.selectMotionLevel($0) { send(command) } }
                ))
                .accessibilityHint("Saves the motion level for all supported scenes.")
                .disabled(!state.canSelectMotionLevel)
                .padding(.top, 12).topRule().padding(.top, 8)
                Note("All supported scenes share these settings. Try them in the enlarged preview.")
                    .padding(.top, 4)
            }
            if let details = state.wallpaperMotionDetails {
                Toggle("Extra Details", isOn: Binding(
                    get: { details }, set: { if let command = state.selectMotionDetails($0) { send(command) } }
                ))
                .accessibilityLabel("Extra Details, \(scene.title)")
                .accessibilityHint("Applies to all supported scenes. \(scene.detailsDescription)")
                .disabled(!state.canSelectMotionDetails)
                .padding(.top, 12).topRule().padding(.top, 8)
                Note(scene.detailsDescription)
            }
        }
    }

    private func thumbnail(_ scene: WinterScene, _ time: PreviewTime) -> CGImage? {
        previewURL(scene, time).flatMap(WallpaperThumbnails.image(at:))
    }

    private func preview(fallback: WinterScene) -> some View {
        let scenes = state.winterScenes
        let selected = state.wallpaperScene ?? WinterScene.auroraFjord.id
        let current = scenes.first { $0.id == selected } ?? fallback
        let choice = Binding(get: { selected }, set: { id in
            if let scene = WinterScene(rawValue: id), let command = state.selectScene(scene) { send(command) }
        })
        return Card(spacing: 12) {
            HStack {
                Heading("Preview")
                Spacer()
                Segments(label: "Preview", choices: PreviewTime.allCases,
                         title: { $0.rawValue.capitalized }, selection: $time)
                    .frame(width: 152)
                    .accessibilityHint("Changes only the gallery previews.")
            }
            photo(current, radius: 12)
                .overlay(alignment: .topTrailing) { enlarge(current, size: 32).padding(12) }
                .padding(.bottom, 5)
            gallery { scene in
                Button { choice.wrappedValue = scene.id } label: {
                    VStack(spacing: 8) {
                        photo(scene, radius: 8)
                        sceneTitle(scene, selected: selected == scene.id)
                    }
                    .foregroundStyle(selected == scene.id ? Color.onAccent : .ink)
                    .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 10)
                    .segmentFill(selected == scene.id)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .disabled(!state.canSelectScene)
            .accessibilityRepresentation {
                Picker("Winter scene", selection: choice) {
                    ForEach(scenes) { Text($0.title).tag($0.id) }
                }
                .pickerStyle(.radioGroup)
                .disabled(!state.canSelectScene)
                .accessibilityHint(state.wallpaper ? "Applies this scene to every screen." : "Saves this scene without changing your desktop.")
            }
            .overlay {
                gallery { scene in
                    VStack(spacing: 8) {
                        Color.clear.aspectRatio(16 / 9, contentMode: .fit)
                            .allowsHitTesting(false)
                            .overlay(alignment: .topTrailing) { enlarge(scene, size: 28).padding(8) }
                        sceneTitle(scene, selected: selected == scene.id).hidden()
                    }
                    .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 10)
                }
            }
            .padding(4)
            .background(Color.well, in: .rect(cornerRadius: 12))
        }
    }

    private func sceneTitle(_ scene: WinterScene, selected: Bool) -> some View {
        Text(scene.title).homeFont(12, selected ? .semibold : .medium)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .frame(minHeight: 16)
    }

    private func gallery<Tile: View>(@ViewBuilder tile: @escaping (WinterScene) -> Tile) -> some View {
        let scenes = state.winterScenes
        return VStack(spacing: 4) {
            ForEach(0..<((scenes.count + 1) / 2), id: \.self) { row in
                HStack(spacing: 4) {
                    tile(scenes[row * 2])
                    if row * 2 + 1 < scenes.count {
                        tile(scenes[row * 2 + 1])
                    } else {
                        Color.clear.frame(height: 1)
                    }
                }
            }
        }
    }

    private func photo(_ scene: WinterScene, radius: CGFloat) -> some View {
        Color.well.aspectRatio(16 / 9, contentMode: .fit)
            .overlay {
                if let image = thumbnail(scene, time) {
                    Image(decorative: image, scale: 2).resizable().interpolation(.high)
                } else {
                    Image(systemName: "photo")
                }
            }
            .clipShape(.rect(cornerRadius: radius))
    }

    private func enlarge(_ scene: WinterScene, size: CGFloat) -> some View {
        Button { enlarged = scene } label: {
            HomeIcon("expand", 16).foregroundStyle(Color(rgb: 0xF3F9FF))
                .frame(width: size, height: size)
                .background(Color(rgb: 0x081F38).opacity(0.76), in: Circle())
                .overlay(Circle().strokeBorder(.white.opacity(0.32)))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Enlarge \(scene.title)")
        .help("Enlarge \(scene.title)")
    }
}
