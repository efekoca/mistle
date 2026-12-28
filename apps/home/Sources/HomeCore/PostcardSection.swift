import AppKit
import SwiftUI
import UniformTypeIdentifiers

// The Objects tab is recreated when switching tabs. Keep an active export cancellable on return.
@MainActor @Observable
public final class PostcardJob {
    public static let shared = PostcardJob()

    enum Format { case picture, clip }
    var format = Format.picture
    var aspect = PostcardAspect.landscape
    var progress: Double?
    var message: String?
    public private(set) var task: Task<Void, Never>?

    func animatesPreview(reduceMotion: Bool, visible: Bool) -> Bool {
        format == .clip && !reduceMotion && visible && progress == nil
    }

    func save(_ scene: PostcardScene) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [format == .picture ? .png : .quickTimeMovie]
        panel.nameFieldStringValue = format == .picture ? "Postcard.png" : "Postcard.mov"
        let finish = { (response: NSApplication.ModalResponse) in
            guard response == .OK, let url = panel.url else { return }
            self.start(scene, to: PostcardDestination(chosen: url))
        }
        // As a sheet it keeps the format from changing under the chosen file name.
        if let window = NSApp.keyWindow {
            panel.beginSheetModal(for: window, completionHandler: finish)
        } else {
            panel.begin(completionHandler: finish)
        }
    }

    func start(_ scene: PostcardScene, to target: PostcardDestination? = nil) {
        guard task == nil else { return }
        let export = PostcardExport(scene: scene, aspect: aspect)
        message = nil
        progress = 0
        task = Task {
            defer {
                progress = nil
                task = nil
            }
            do {
                if format == .clip, let target {
                    try await export.clip(to: target) { value in
                        await MainActor.run { self.progress = value }
                    }
                } else {
                    let data = try await export.picture(to: target)
                    if target == nil {
                        let board = NSPasteboard.general
                        board.clearContents()
                        guard board.setData(data, forType: .png) else { throw PostcardError.copying }
                        message = "Picture copied."
                    }
                }
            } catch is CancellationError {
                message = "Export canceled."
            } catch {
                message = error.localizedDescription
            }
        }
    }

    func cancel() { task?.cancel() }

    /// An export that hangs doesn't keep the app from quitting for ever.
    public func waitForEnd(atMost wait: Duration = .seconds(60)) async {
        let limit = ContinuousClock.now + wait
        while task != nil, .now < limit { try? await Task.sleep(for: .milliseconds(50)) }
    }
}

struct PostcardSection: View {
    let state: AgentState
    @Bindable var job = PostcardJob.shared
    var light: (Date) -> PreviewTime = { Postcard.light(at: $0) }
    @State var scene: PostcardScene?
    @State var image: CGImage?
    @State var loadError: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.windowVisible) private var visible

    private struct Preview: Equatable {
        let card: Postcard
        let aspect: PostcardAspect
        let animated: Bool
    }

    var body: some View {
        Card(spacing: 4) {
            Heading("Postcard")
            TimelineView(.everyMinute) { timeline in
                let card = Postcard(state, time: light(timeline.date))
                let animated = job.animatesPreview(reduceMotion: reduceMotion, visible: visible)
                let request = Preview(card: card, aspect: job.aspect, animated: animated)
                VStack(alignment: .leading, spacing: 4) {
                    thumbnail(card).padding(.vertical, 8)
                    options.disabled(job.progress != nil)
                    AdaptiveRow {
                        Note(job.format == .picture
                             ? "PNG, \(job.aspect.width) × \(job.aspect.height)" : "MOV, 6 seconds, silent")
                    } actions: {
                        actions.disabled(job.progress == nil && (scene?.card != card || image == nil || loadError != nil))
                    }
                    .frame(minHeight: 40)
                    if let notice = loadError ?? job.message { Note(notice) }
                }
                .task(id: visible ? request : nil) { if visible { await preview(request) } }
            }
            Note("Made from your Mistle scene and objects. Your windows and personal wallpaper stay private.")
        }
    }

    private func thumbnail(_ card: Postcard) -> some View {
        Color.well.aspectRatio(16 / 9, contentMode: .fit)
            .clipShape(.rect(cornerRadius: 12))
            .overlay {
                if let image {
                    Image(decorative: image, scale: 2)
                        .resizable().interpolation(.high).scaledToFit()
                        .clipShape(.rect(cornerRadius: job.aspect == .portrait ? 8 : 12))
                } else if loadError != nil {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.secondary)
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            .accessibilityElement()
            .accessibilityLabel("Postcard preview")
            .accessibilityValue(card.scene?.title ?? "Unavailable")
    }

    private var options: some View {
        HStack(spacing: 8) {
            Segments(label: "Postcard format", choices: [PostcardJob.Format.picture, .clip],
                     title: { $0 == .picture ? "Picture" : "Clip" }, selection: $job.format)
                .accessibilityHint("Choose a picture or a silent six-second loop.")
            Segments(label: "Postcard aspect ratio", choices: PostcardAspect.allCases, title: \.rawValue,
                     spokenTitle: { $0 == .landscape ? "Landscape, 16 by 9" : "Portrait, 9 by 16" },
                     selection: $job.aspect)
                .accessibilityHint("Choose landscape or a centered portrait crop.")
        }
        .onChange(of: job.aspect) { job.message = nil }
        .onChange(of: job.format) { job.message = nil }
    }

    @ViewBuilder private var actions: some View {
        if job.progress != nil, job.format == .picture {
            ProgressView("Preparing picture…")
                .progressViewStyle(.circular)
        } else if let progress = job.progress {
            HStack {
                ProgressView(value: progress) { Text("Saving…") }
                    .progressViewStyle(.linear)
                    .accessibilityLabel("Postcard export progress")
                Button("Cancel", action: job.cancel)
                    .accessibilityHint("Stops the export and discards the unfinished file.")
            }
        } else {
            HStack {
                if job.format == .picture {
                    Button("Copy") { if let scene { job.start(scene) } }
                        .accessibilityLabel("Copy picture")
                        .accessibilityHint("Copies the full-size PNG to the clipboard.")
                }
                Button("Save…") { if let scene { job.save(scene) } }
                    .buttonStyle(HomeButton(primary: true))
                    .accessibilityLabel(job.format == .picture ? "Save picture" : "Save clip")
                    .accessibilityHint("Choose a name and location for the postcard.")
            }
        }
    }

    private func preview(_ request: Preview) async {
        do {
            if scene?.card != request.card {
                image = nil
                let loaded = try await request.card.load()
                try Task.checkCancellation()
                scene = loaded
            }
            guard let scene else { return }
            try await PostcardExport(scene: scene, aspect: request.aspect).preview(animated: request.animated) {
                guard !Task.isCancelled else { return }
                loadError = nil
                image = $0
            }
        } catch {
            guard !Task.isCancelled else { return }
            image = nil
            loadError = error.localizedDescription
        }
    }
}

private extension PostcardExport {
    #if compiler(>=6.2)
    @concurrent
    #endif
    func preview(animated: Bool, show: @MainActor @Sendable (CGImage) -> Void) async throws {
        let renderer = try PostcardRenderer(scene, aspect: aspect, preview: true)
        let start = ProcessInfo.processInfo.systemUptime
        repeat {
            let time = animated ? ProcessInfo.processInfo.systemUptime - start : 0
            let frame = try renderer.frame(at: time)
            try Task.checkCancellation()
            await show(frame)
            if !animated { return }
            try await Task.sleep(for: .milliseconds(80))
        } while !Task.isCancelled
    }
}
