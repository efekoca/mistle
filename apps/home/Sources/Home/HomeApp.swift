// Home: the settings window, and the first-run tour when the agent opens it with `--tour`. It quits
// when its window closes, so it takes no memory while unused.

import AppKit
import HomeCore
import SwiftUI

@main
struct HomeApp: App {
    @NSApplicationDelegateAdaptor private var delegate: Delegate
    @State private var agent = Agent()

    var body: some Scene {
        Window("Mistle", id: "home") {
            Root(agent: agent, delegate: delegate)
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentSize)
    }
}

struct Root: View {
    let agent: Agent
    let delegate: Delegate
    private let tourStore: TourStore
    @State private var touring: Bool

    init(agent: Agent, delegate: Delegate, tourStore: TourStore = TourStore()) {
        self.agent = agent
        self.delegate = delegate
        self.tourStore = tourStore
        _touring = State(initialValue: tourStore.shouldShowOnLaunch())
    }

    var body: some View {
        SettingsView(
            agent: agent,
            showTour: touring,
            finishTour: {
                tourStore.markCompleted()
                touring = false
            },
            openTour: { touring = true }
        )
        // Read in a view's body, so that a change redraws it.
        .environment(\.windowVisible, delegate.visible)
        .background(
            WindowSizer { delegate.applyOpeningFrame(to: $0) }
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        )
        .onAppear { agent.connect() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            agent.refreshLoginStatus()
        }
    }
}

private struct WindowSizer: NSViewRepresentable {
    let onWindow: @MainActor (NSWindow) -> Void

    func makeNSView(context: Context) -> SizerView {
        SizerView(onWindow: onWindow)
    }

    func updateNSView(_ view: SizerView, context: Context) {}

    final class SizerView: NSView {
        let onWindow: @MainActor (NSWindow) -> Void
        private var scheduled = false

        init(onWindow: @escaping @MainActor (NSWindow) -> Void) {
            self.onWindow = onWindow
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard !scheduled, window != nil else { return }
            scheduled = true
            // Wait one main-queue turn so SwiftUI finishes restoring the autosaved frame.
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated {
                    guard let self, let window = self.window else { return }
                    self.onWindow(window)
                }
            }
        }
    }
}

@MainActor
@Observable
final class Delegate: NSObject, NSApplicationDelegate {
    private(set) var visible = true
    @ObservationIgnored private var observer: NSObjectProtocol?
    @ObservationIgnored private var sizedOpeningWindow = false

    func applyOpeningFrame(to window: NSWindow) {
        guard !sizedOpeningWindow else { return }
        sizedOpeningWindow = true
        guard let visible = window.screen?.visibleFrame ?? NSScreen.main?.visibleFrame else { return }
        let target = HomeWindow.openingFrame(saved: window.frame, visible: visible)
        if target != window.frame {
            window.setFrame(target, display: true)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        observer = NotificationCenter.default.addObserver(
            forName: NSWindow.didChangeOcclusionStateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.visible = NSApp.windows.contains { $0.isVisible && $0.occlusionState.contains(.visible) }
            }
        }
    }

    // A clip takes a few seconds to save, and the window can close right after the file is named.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        guard let export = PostcardJob.shared.task else { return true }
        Task {
            await export.value
            // It can be open again by now.
            if !sender.windows.contains(where: { $0.isVisible || $0.isMiniaturized }) { sender.terminate(nil) }
        }
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let export = PostcardJob.shared.task else { return .terminateNow }
        Task {
            await export.value
            sender.reply(toApplicationShouldTerminate: true)
        }
        // A clip that hangs doesn't keep the user from logging out.
        Task {
            try? await Task.sleep(for: .seconds(60))
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}
