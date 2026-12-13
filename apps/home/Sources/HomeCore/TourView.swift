// The first-run tour. It shows nothing of its own: each page points at the snow already falling on
// the user's screen, and the blizzard page previews on it while the page is up.

import SwiftUI

public struct TourView: View {
    let agent: Agent
    let done: () -> Void
    @State private var page = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(agent: Agent, startingAt page: Int = 0, done: @escaping () -> Void) {
        self.agent = agent
        self.done = done
        _page = State(initialValue: page)
    }

    private static let count = 6

    public var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Group {
                switch page {
                case 0: Welcome(agent: agent)
                case 1: Page(
                        title: "Carry It Along", symbol: "macwindow",
                        text: "Drag a window slowly and its snow rides along. Jerk it away and the snow slides off the back; stop it short and the snow flies on.")
                case 2: Page(
                        title: "Brush It Off", symbol: "cursorarrow.motionlines",
                        text: "Run the pointer through a pile of snow to sweep it away.")
                case 3: Blizzard(agent: agent)
                case 4: DockPage(agent: agent)
                default: Page(
                        title: "That’s It", symbol: "menubar.rectangle",
                        text: "Pause the snow, change it or open these settings from ❄ in the menu bar.")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .transition(reduceMotion ? .identity : .opacity)
            .id(page)

            HStack {
                Text("\(page + 1) of \(Self.count)")
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Page \(page + 1) of \(Self.count)")
                Spacer()
                if page > 0 {
                    Button("Back") { go(-1) }
                }
                if page < Self.count - 1 {
                    Button("Continue") { go(1) }.keyboardShortcut(.defaultAction)
                } else {
                    Button("Done", action: done).keyboardShortcut(.defaultAction)
                }
            }
        }
        .padding(24)
        .frame(width: 460, height: 320)
    }

    private func go(_ step: Int) {
        withAnimation(reduceMotion ? nil : .default) { page += step }
    }
}

struct Page<Extra: View>: View {
    let title: String
    let symbol: String
    let text: String
    @ViewBuilder var extra: Extra

    init(title: String, symbol: String, text: String, @ViewBuilder extra: () -> Extra = { EmptyView() }) {
        self.title = title
        self.symbol = symbol
        self.text = text
        self.extra = extra()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 34))
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
            Text(text).fixedSize(horizontal: false, vertical: true)
            extra
        }
    }
}

struct Welcome: View {
    let agent: Agent

    var body: some View {
        Page(
            title: "It’s Snowing", symbol: "snowflake",
            text: "Snow falls over your desktop and settles on windows, the Dock and the bottom of the screen. It asks for no permissions."
        ) {
            if let state = agent.state {
                Picker(
                    "Density",
                    selection: Binding(get: { state.density }, set: { agent.send(.setDensity($0)) })
                ) {
                    ForEach(state.densities, id: \.self) { Text($0) }
                }
                .frame(maxWidth: 260)
            } else {
                NotRunning()
            }
        }
    }
}

/// Shows the heaviest snow in the strongest wind while the page can be seen, without saving it.
struct Blizzard: View {
    let agent: Agent
    @Environment(\.windowVisible) private var visible

    var body: some View {
        Page(
            title: "Let It Blow", symbol: "wind.snow",
            text: "This is a blizzard. It lasts while this page is open and isn’t saved; choose the wind you like in the settings."
        )
        .onChange(of: visible && agent.state != nil, initial: true) { _, show in preview(show) }
        .onDisappear { preview(false) }
    }

    private func preview(_ on: Bool) {
        guard let state = agent.state else { return }
        agent.send(on ? .preview(density: state.densities.last, wind: state.winds.last) : .endPreview)
    }
}

struct DockPage: View {
    let agent: Agent

    var body: some View {
        Page(
            title: "Dock Support", symbol: "dock.rectangle",
            text: "Optional. With Accessibility, snow finds the Dock on any side and when it hides, and falls from windows you minimise. macOS asks for permission only if you turn it on."
        ) {
            if let state = agent.state {
                Toggle(
                    "Dock Support",
                    isOn: Binding(get: { state.dockSupport != .off }, set: { agent.send(.setDockSupport($0)) }))
            }
        }
    }
}
