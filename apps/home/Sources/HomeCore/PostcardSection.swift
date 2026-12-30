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
    private var notice: (() -> String)?
    var message: String? { notice?() }
    func clearMessage() { notice = nil }
    public private(set) var task: Task<Void, Never>?

    func animatesPreview(reduceMotion: Bool, visible: Bool) -> Bool {
        format == .clip && !reduceMotion && visible && progress == nil
    }

    func save(_ scene: PostcardScene) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [format == .picture ? .png : .quickTimeMovie]
        panel.nameFieldStringValue = format == .picture ? tr("Postcard.png") : tr("Postcard.mov")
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
        clearMessage()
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
                        notice = { tr("Picture copied.") }
                    }
                }
            } catch is CancellationError {
                notice = { tr("Export canceled.") }
            } catch {
                notice = { error.localizedDescription }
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
            Heading(tr("Postcard"))
            TimelineView(.everyMinute) { timeline in
                let card = Postcard(state, time: light(timeline.date))
                let animated = job.animatesPreview(reduceMotion: reduceMotion, visible: visible)
                let request = Preview(card: card, aspect: job.aspect, animated: animated)
                VStack(alignment: .leading, spacing: 4) {
                    thumbnail(card).padding(.vertical, 8)
                    options.disabled(job.progress != nil)
                    AdaptiveRow {
                        Note(job.format == .picture
                             ? tr("PNG, {0} × {1}", job.aspect.width, job.aspect.height) : tr("MOV, 6 seconds, silent"))
                    } actions: {
                        actions.disabled(job.progress == nil && (scene?.card != card || image == nil || loadError != nil))
                    }
                    .frame(minHeight: 40)
                    if let notice = loadError ?? job.message { Note(notice) }
                }
                .task(id: visible ? request : nil) { if visible { await preview(request) } }
            }
            Note(tr("Made from your Mistle scene and objects. Your windows and personal wallpaper stay private."))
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
            .accessibilityLabel(tr("Postcard preview"))
            .accessibilityValue(card.scene?.title ?? tr("Unavailable"))
    }

    private var options: some View {
        HStack(spacing: 8) {
            Segments(label: tr("Postcard format"), choices: [PostcardJob.Format.picture, .clip],
                     title: { $0 == .picture ? tr("Picture") : tr("Clip") }, selection: $job.format)
                .accessibilityHint(tr("Choose a picture or a silent six-second loop."))
            Segments(label: tr("Postcard aspect ratio"), choices: PostcardAspect.allCases, title: \.title,
                     spokenTitle: { $0 == .landscape ? tr("Landscape, 16 by 9") : tr("Portrait, 9 by 16") },
                     selection: $job.aspect)
                .accessibilityHint(tr("Choose landscape or a centered portrait crop."))
        }
        .onChange(of: job.aspect) { job.clearMessage() }
        .onChange(of: job.format) { job.clearMessage() }
    }

    @ViewBuilder private var actions: some View {
        if job.progress != nil, job.format == .picture {
            ProgressView(tr("Preparing picture…"))
                .progressViewStyle(.circular)
        } else if let progress = job.progress {
            HStack {
                ProgressView(value: progress) { Text(label: tr("Saving…")) }
                    .progressViewStyle(.linear)
                    .accessibilityLabel(tr("Postcard export progress"))
                Button(label: tr("Cancel"), action: job.cancel)
                    .accessibilityHint(tr("Stops the export and discards the unfinished file."))
            }
        } else {
            HStack {
                if job.format == .picture {
                    Button(label: tr("Copy")) { if let scene { job.start(scene) } }
                        .accessibilityLabel(tr("Copy picture"))
                        .accessibilityHint(tr("Copies the full-size PNG to the clipboard."))
                }
                Button(label: tr("Save…")) { if let scene { job.save(scene) } }
                    .buttonStyle(HomeButton(primary: true))
                    .accessibilityLabel(job.format == .picture ? tr("Save picture") : tr("Save clip"))
                    .accessibilityHint(tr("Choose a name and location for the postcard."))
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
