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
                .ignoresSafeArea(.container, edges: .top)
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
        .onAppear { agent.connect() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            agent.refreshLoginStatus()
        }
    }
}

@MainActor
@Observable
final class Delegate: NSObject, NSApplicationDelegate {
    private(set) var visible = true
    @ObservationIgnored private var observer: NSObjectProtocol?

    func applicationDidFinishLaunching(_ notification: Notification) {
        observer = NotificationCenter.default.addObserver(
            forName: NSWindow.didChangeOcclusionStateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.visible = NSApp.windows.contains { $0.isVisible && $0.occlusionState.contains(.visible) }
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}
