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
            "At sunset and at night, chimney smoke drifts above glowing windows and streetlamps."
        case .pineValley:
            "At sunset and at night, chimney smoke drifts above the lit cabin. The dock lantern shimmers on the lake."
        case .auroraFjord:
            "The aurora moves at sunset and at night. The lighthouse also shines at dawn."
        case .lanternBridge:
            "At sunset and at night, lanterns flicker and their reflections ripple on the water."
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
            kCGImageSourceThumbnailMaxPixelSize: 480,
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
        Section {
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
            if !state.winterScenes.isEmpty {
                Picker("Preview", selection: $time) {
                    Text("Day").tag(PreviewTime.day)
                    Text("Night").tag(PreviewTime.night)
                }
                .pickerStyle(.segmented)
                .accessibilityHint("Changes only the gallery previews.")
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12), count: 2), spacing: 12) {
                    ForEach(state.winterScenes, id: \.self) { scene in
                        tile(scene)
                    }
                }
                .padding(.vertical, 4)
                .sheet(item: $enlarged) { scene in
                    WallpaperPreview(state: state, send: send, thumbnail: thumbnail, scene: scene, time: time)
                }
            }
            if let scene = state.selectedScene, let motion = state.sceneMotion(for: scene) {
                let note = "\(scene.motionDescription) Reduce Motion keeps the scene still."
                Toggle(isOn: Binding(get: { motion }, set: { send(.setWallpaperMotion($0)) })) {
                    Text("Scene Motion")
                    Note(note)
                }
                .accessibilityLabel("Scene Motion, \(scene.title)")
                .accessibilityHint("Turns motion on or off for all supported scenes. \(note)")
                .disabled(state.wallpaperChanging == true)
                if let level = state.wallpaperMotionLevel {
                    VStack(alignment: .leading, spacing: 6) {
                        Picker("Motion Level", selection: Binding(
                            get: { level },
                            set: { if let command = state.selectMotionLevel($0) { send(command) } }
                        )) {
                            ForEach(MotionLevel.allCases, id: \.self) { level in
                                Text(level.title).tag(level)
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .accessibilityHint("Saves the motion level for all supported scenes.")
                        .disabled(!state.canSelectMotionLevel)
                        Note("All supported scenes share these settings. Try them in the enlarged Night preview.")
                    }
                }
                if let details = state.wallpaperMotionDetails {
                    Toggle(isOn: Binding(
                        get: { details },
                        set: { if let command = state.selectMotionDetails($0) { send(command) } }
                    )) {
                        Text("Extra Details")
                        Note(scene.detailsDescription)
                    }
                    .accessibilityLabel("Extra Details, \(scene.title)")
                    .accessibilityHint("Applies to all supported scenes. \(scene.detailsDescription)")
                    .disabled(!state.canSelectMotionDetails)
                }
            }
        } header: {
            Text("Wallpaper")
        } footer: {
            if state.wallpaper {
                Note("The wallpaper changes with the time of day. Turn it off to restore your previous pictures.")
            } else if !state.winterScenes.isEmpty && !state.canApplyWallpaper {
                Note("You can still preview and save a scene without changing your desktop.")
            } else if !state.winterScenes.isEmpty {
                Note("Choose a scene to save it. Turn on Winter Wallpaper to use it on the current desktop of each screen.")
            } else if state.wallpaperAvailable {
                Note("Changes with the time of day. Turning it off restores your previous pictures on the current desktop.")
            } else if state.wallpaperBlocker == nil {
                Note("This build has no wallpapers yet.")
            }
        }
    }

    private func thumbnail(_ scene: WinterScene, _ time: PreviewTime) -> CGImage? {
        previewURL(scene, time).flatMap(WallpaperThumbnails.image(at:))
    }

    private func tile(_ scene: WinterScene) -> some View {
        let selected = scene.rawValue == (state.wallpaperScene ?? WinterScene.auroraFjord.rawValue)
        let shape = RoundedRectangle(cornerRadius: 7)
        return Button {
            if let command = state.selectScene(scene) { send(command) }
        } label: {
            VStack(spacing: 5) {
                shape.fill(.quaternary)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .overlay {
                        if let image = thumbnail(scene, time) {
                            Image(decorative: image, scale: 1).resizable().interpolation(.high)
                        } else {
                            Image(systemName: "photo")
                        }
                    }
                    .clipShape(shape)
                    .overlay(shape.strokeBorder(.black.opacity(0.12)))
                    .overlay {
                        if selected {
                            RoundedRectangle(cornerRadius: 9).stroke(Color.accentColor, lineWidth: 2).padding(-2)
                        }
                    }
                HStack(spacing: 4) {
                    if selected {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.accentColor)
                    }
                    Text(scene.title).fontWeight(selected ? .semibold : .regular)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!state.canSelectScene)
        .accessibilityLabel(scene.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityHint(state.wallpaper ? "Applies this scene to every screen." : "Saves this scene without changing your desktop.")
        .overlay(alignment: .topTrailing) {
            Button {
                enlarged = scene
            } label: {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 25, height: 25)
                    .background(.black.opacity(0.53), in: Circle())
                    .frame(width: 37, height: 37)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Enlarge \(scene.title)")
            .help("Enlarge \(scene.title)")
        }
    }
}
