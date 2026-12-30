import AppKit
import SwiftUI

/// Browsing is local to the sheet. Saving a level and applying a scene are explicit actions.
struct WallpaperPreview: View {
    let state: AgentState
    let send: (Command) -> Void
    let thumbnail: (WinterScene, PreviewTime) -> CGImage?
    @State var scene: WinterScene
    @State var time: PreviewTime
    var width: CGFloat? = nil
    @State private var screenSize = previewSize(on: NSScreen.main)
    @State private var zoom = ArtworkZoom()
    @Environment(\.dismiss) private var dismiss
    @Environment(\.homeTextScale) private var textScale

    private static func previewSize(on screen: NSScreen?) -> CGSize {
        let fallback = CGSize(width: 1280, height: 800)
        return previewSize(frame: screen?.frame.size ?? fallback, visible: screen?.visibleFrame.size ?? fallback)
    }

    static func previewSize(frame: CGSize, visible: CGSize) -> CGSize {
        let aspect = frame.width / frame.height
        let width = floor(min(1280, visible.width - 80, (visible.height - 156) * aspect))
        return CGSize(width: width, height: width / aspect)
    }

    private var size: CGSize {
        guard let width else { return screenSize }
        return CGSize(width: width, height: width * screenSize.height / screenSize.width)
    }

    var body: some View {
        VStack(spacing: 0) {
            ArtworkCanvas(
                scene: scene, time: time, size: size, state: state, send: send,
                zoom: $zoom, image: thumbnail(scene, time)
            )
            .transition(.identity)
            .id(scene.id + time.rawValue)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 16) {
                    navigation.fixedSize()
                    Spacer(minLength: 0)
                    lighting
                    magnification
                    Spacer(minLength: 0)
                    actions.fixedSize()
                }
                VStack(spacing: 12) {
                    HStack(spacing: 12) {
                        navigation.fixedSize()
                        Spacer(minLength: 8)
                        actions.fixedSize()
                    }
                    HStack(spacing: 12) {
                        lighting
                        Spacer(minLength: 8)
                        magnification
                    }
                }
                VStack(alignment: .leading, spacing: 12) {
                    navigation
                    HStack(spacing: 12) {
                        lighting
                        Spacer(minLength: 8)
                        magnification
                    }
                    HStack {
                        Spacer(minLength: 0)
                        actions
                    }
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 14)
        }
        .frame(width: size.width)
        .background(Color.canvas)
        .foregroundStyle(Color.ink)
        .tint(Color.accent)
        .environment(\.colorScheme, .dark)
        .preferredColorScheme(.dark)
    }

    private var navigation: some View {
        HStack(spacing: 10) {
            ControlGroup {
                Button(tr("Previous Scene"), systemImage: "chevron.left") { move(-1) }
                    .keyboardShortcut(.leftArrow, modifiers: [])
                    .help(tr("Previous scene (←)"))
                Button(tr("Next Scene"), systemImage: "chevron.right") { move(1) }
                    .keyboardShortcut(.rightArrow, modifiers: [])
                    .help(tr("Next scene (→)"))
            }
            .labelStyle(.iconOnly)
            .frame(width: 80)
            .disabled(state.winterScenes.count < 2)
            Text(scene.title).homeFont(13, .semibold).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
        }
    }

    private var lighting: some View {
        Segments(label: tr("Preview"), choices: PreviewTime.allCases,
                 title: \.title, selection: $time)
            .frame(width: 144 * textScale)
    }

    private var magnification: some View {
        ControlGroup {
            Button(tr("Zoom Out"), systemImage: "minus.magnifyingglass") {
                zoom.scale(to: zoom.factor - 0.5, in: size)
            }
            .keyboardShortcut("-", modifiers: .command)
            .disabled(zoom.factor <= 1)
            .help(tr("Zoom out"))
            Button {
                zoom = ArtworkZoom()
            } label: {
                Text(zoom.factor == 1 ? tr("Fit") : tr("{0}%", Int((zoom.factor * 100).rounded())))
                    .monospacedDigit().frame(minWidth: 44)
            }
            .keyboardShortcut("0", modifiers: .command)
            .accessibilityLabel(tr("Fit to Window"))
            .accessibilityValue(tr("{0}%", Int((zoom.factor * 100).rounded())))
            .help(tr("Fit to window"))
            Button(tr("Zoom In"), systemImage: "plus.magnifyingglass") {
                zoom.scale(to: zoom.factor + 0.5, in: size)
            }
            .keyboardShortcut("=", modifiers: .command)
            .disabled(zoom.factor >= ArtworkZoom.limit)
            .help(tr("Zoom in"))
        }
        .labelStyle(.iconOnly)
        .fixedSize()
    }

    private var actions: some View {
        HStack(spacing: 12) {
            if scene.id == state.wallpaperScene {
                Label(tr("Selected"), systemImage: "checkmark.circle.fill")
                    .homeFont(12, .medium)
                    .foregroundStyle(.secondary)
            } else if let command = state.selectScene(scene) {
                Button(label: state.wallpaper ? tr("Apply Scene") : tr("Select Scene")) {
                    send(command)
                    dismiss()
                }
            }
            Button(label: tr("Done")) { dismiss() }.keyboardShortcut(.cancelAction)
        }
        .buttonStyle(HomeButton())
    }

    private func move(_ step: Int) {
        let scenes = state.winterScenes
        guard scenes.count > 1, let i = scenes.firstIndex(of: scene) else { return }
        scene = scenes[(i + step + scenes.count) % scenes.count]
        zoom = ArtworkZoom()
    }
}

/// Scale around the detail under the pointer and keep all four edges covered.
struct ArtworkZoom: Equatable {
    static let limit: CGFloat = 3
    private(set) var factor: CGFloat = 1
    private(set) var offset = CGSize.zero

    mutating func scale(to value: CGFloat, at anchor: UnitPoint = .center, in size: CGSize) {
        let next = min(Self.limit, max(1, value))
        let ratio = next / factor
        factor = next
        pan(by: CGSize(
            width: (ratio - 1) * (offset.width - (anchor.x - 0.5) * size.width),
            height: (ratio - 1) * (offset.height - (anchor.y - 0.5) * size.height)
        ), in: size)
    }

    mutating func pan(by delta: CGSize, in size: CGSize) {
        func clamp(_ value: CGFloat, _ length: CGFloat) -> CGFloat {
            let edge = length * (factor - 1) / 2
            return min(edge, max(-edge, value))
        }
        offset.width = clamp(offset.width + delta.width, size.width)
        offset.height = clamp(offset.height + delta.height, size.height)
    }
}

/// The canvas identity scopes playback and trials to one scene and lighting choice.
struct PreviewMotion {
    var override: Bool?
    private var trial: MotionLevel?
    private var trialDetails: Bool?

    func level(saved: MotionLevel?) -> MotionLevel {
        // Boolean-only agents used the original, gentle animation.
        guard let saved else { return .gentle }
        return trial ?? saved
    }

    mutating func tryLevel(_ level: MotionLevel) {
        trial = level
        override = true
    }

    func details(saved: Bool?) -> Bool? {
        saved.map { trialDetails ?? $0 }
    }

    mutating func tryDetails(_ on: Bool) {
        trialDetails = on
        override = true
    }

    func saveLevel(for scene: WinterScene, in state: AgentState) -> Command? {
        guard let trial, scene == state.selectedScene else { return nil }
        return state.selectMotionLevel(trial)
    }

    func playback(
        scene: WinterScene, imageSize: CGSize,
        state: AgentState, reduceMotion: Bool, available: @autoclosure () -> Bool
    ) -> Bool? {
        // Bundled JPEG fallbacks are 1600 × 900 and thumbnails are at most 800 px.
        let framed = (imageSize.width == 3840 && (imageSize.height == 2160 || imageSize.height == 2400))
            || imageSize == CGSize(width: 5120, height: 2160)
        guard let wallpaperMotion = state.sceneMotion(for: scene),
            !reduceMotion, framed, available()
        else { return nil }
        return override ?? wallpaperMotion
    }
}

private struct ArtworkCanvas: View {
    let scene: WinterScene
    let time: PreviewTime
    let size: CGSize
    let state: AgentState
    let send: (Command) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var motion = PreviewMotion()
    @Binding var zoom: ArtworkZoom
    @State private var initial: ArtworkZoom?
    @State var image: CGImage?
    @State private var failed = false

    var body: some View {
        let imageSize = image.map { CGSize(width: $0.width, height: $0.height) } ?? .zero
        let playing = motion.playback(
            scene: scene, imageSize: imageSize, state: state,
            reduceMotion: reduceMotion, available: AuroraPreview.available
        )
        ZStack {
            if failed {
                ContentUnavailableView(tr("Preview Unavailable"), systemImage: "photo")
            } else if let image {
                Image(decorative: image, scale: 1)
                    .resizable().interpolation(.high).scaledToFill()
                    .frame(width: size.width * zoom.factor, height: size.height * zoom.factor)
                    .offset(zoom.offset)
            } else {
                ProgressView()
            }
        }
        .frame(width: size.width, height: size.height)
        .background(.black)
        .overlay {
            if playing == true {
                AuroraPreview(
                    imageSize: imageSize, viewport: size, zoom: zoom,
                    level: motion.level(saved: state.wallpaperMotionLevel), scene: scene, time: time,
                    wind: state.wind, details: motion.details(saved: state.wallpaperMotionDetails) ?? false
                )
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }
        }
        .clipped()
        .contentShape(Rectangle())
        .gesture(MagnifyGesture().onChanged { value in
            if initial == nil { initial = zoom }
            var next = initial ?? zoom
            next.scale(to: next.factor * value.magnification, at: value.startAnchor, in: size)
            zoom = next
        }.onEnded { _ in initial = nil })
        .gesture(DragGesture().onChanged { value in
            if initial == nil { initial = zoom }
            var next = initial ?? zoom
            next.pan(by: value.translation, in: size)
            zoom = next
        }.onEnded { _ in initial = nil })
        .onTapGesture(count: 2) { point in
            let anchor = UnitPoint(x: point.x / size.width, y: point.y / size.height)
            zoom.scale(to: zoom.factor > 1 ? 1 : 2, at: anchor, in: size)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel(failed ? tr("Preview unavailable") : tr("{0}, {1} preview", scene.title, lower(time.title)))
        .help(tr("Double-click to zoom. Drag to move around."))
        .overlay(alignment: .bottomTrailing) {
            if let playing {
                PreviewMotionControls(scene: scene, time: time, state: state, playing: playing, motion: $motion, send: send)
                    .padding(14)
            }
        }
        .task {
            let loaded = await WallpaperArtwork.load(scene, time: time, aspect: size.width / size.height)
            guard !Task.isCancelled else { return }
            image = loaded
            failed = loaded == nil
        }
    }
}

struct PreviewMotionControls: View {
    let scene: WinterScene
    let time: PreviewTime
    let state: AgentState
    let playing: Bool
    @Binding var motion: PreviewMotion
    let send: (Command) -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                saveLevel
                levelPicker
                buttons
            }
            VStack(alignment: .trailing, spacing: 6) {
                levelPicker
                HStack(spacing: 8) {
                    saveLevel
                    buttons
                }
            }
        }
        .padding(6)
        .background(.black.opacity(0.62), in: RoundedRectangle(cornerRadius: 20))
    }

    @ViewBuilder private var saveLevel: some View {
        if let command = motion.saveLevel(for: scene, in: state) {
            let hint = tr("Use {0} for all supported scenes.", motion.level(saved: state.wallpaperMotionLevel).title)
            Button(label: tr("Save Level")) { send(command) }
                .buttonStyle(HomeButton(primary: true))
                .accessibilityHint(hint)
                .help(hint)
        }
    }

    @ViewBuilder private var levelPicker: some View {
        if let saved = state.wallpaperMotionLevel {
            Segments(label: tr("{0} Preview Motion Level", scene.title), choices: MotionLevel.allCases, title: \.title,
                     selection: Binding(get: { motion.level(saved: saved) }, set: { motion.tryLevel($0) }))
            .frame(minWidth: 184).fixedSize(horizontal: true, vertical: false)
            .accessibilityHint(tr("Changes only this preview."))
            .help(tr("Try a motion level without changing the desktop."))
        }
    }

    @ViewBuilder private var buttons: some View {
        // The extra details are plays of lamplight.
        if time == .night, let details = motion.details(saved: state.wallpaperMotionDetails) {
            let showing = playing && details
            let title = showing ? tr("Hide Extra Details in Preview") : tr("Show Extra Details in Preview")
            Button {
                motion.tryDetails(!showing)
            } label: {
                Image(systemName: "sparkles")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(showing ? .black : .white)
                    .frame(width: 28, height: 28)
                    .background(showing ? .white : .clear, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text(title))
            .accessibilityHint(tr("Changes only this preview.") + " " + scene.detailsDescription)
            .help(title)
        }
        let title = playing ? tr("Stop {0} Preview", scene.title) : tr("Play {0} Preview", scene.title)
        Button {
            motion.override = !playing
        } label: {
            Image(systemName: playing ? "stop.fill" : "play.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 28, height: 28)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .keyboardShortcut("p", modifiers: [.command, .shift])
        .accessibilityLabel(Text(title))
        .accessibilityHint(tr("Changes only this preview."))
        .help(tr("{0} (⇧⌘P)", title))
    }
}
