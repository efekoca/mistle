// The settings window. Every control sends a command and shows what the agent says back, so the
// window and the menu bar always agree.

import AppKit
import SwiftUI

public struct SettingsView: View {
    let agent: Agent
    let openTour: () -> Void

    public init(agent: Agent, openTour: @escaping () -> Void) {
        self.agent = agent
        self.openTour = openTour
    }

    public var body: some View {
        Group {
            if let state = agent.state {
                Form {
                    SnowSection(state: state, send: agent.send)
                    ScreensSection(state: state, send: agent.send)
                    WindowsSection(state: state, send: agent.send)
                    DockSection(state: state, send: agent.send)
                    WallpaperSection(state: state, send: agent.send)
                    Section {
                        Button("Take the Tour Again", action: openTour)
                    }
                }
                .formStyle(.grouped)
            } else {
                NotRunning()
            }
        }
        .frame(width: 460)
        .frame(minHeight: 420, idealHeight: 640)
    }
}

/// Text that explains a control, under it.
struct Note: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }
}

struct SnowSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section("Snow") {
            LabeledContent("Status", value: state.status)
            Toggle(
                "Snow Falls",
                isOn: Binding(get: { !state.paused }, set: { send(.setPaused(!$0)) }))
            .accessibilityHint("Pauses or resumes the snow on every screen.")
            Picker(
                "Density",
                selection: Binding(get: { state.density }, set: { send(.setDensity($0)) })
            ) {
                ForEach(state.densities, id: \.self) { Text($0) }
            }
            Picker(
                "Wind",
                selection: Binding(get: { state.wind }, set: { send(.setWind($0)) })
            ) {
                ForEach(state.winds, id: \.self) { Text($0) }
            }
        }
    }
}

struct ScreensSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            ForEach(state.screens) { screen in
                Toggle(
                    screen.name,
                    isOn: Binding(get: { screen.on }, set: { send(.setScreen(key: screen.key, on: $0)) }))
                .accessibilityHint("Shows snow on this screen.")
            }
        } header: {
            Text("Screens")
        } footer: {
            Note("A screen turned off keeps its snow for when you turn it back on.")
        }
    }
}

struct WindowsSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            Toggle(
                "Keep Windows Clean",
                isOn: Binding(get: { state.keepWindowsClean }, set: { send(.setKeepWindowsClean($0)) }))
            .accessibilityHint("Snow stops settling on windows.")
        } header: {
            Text("Windows")
        } footer: {
            Note(
                "Snow on windows falls off, and from then on passes in front of them to settle on the Dock and the bottom of the screen."
            )
        }
    }
}

struct DockSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            Toggle(
                "Dock Support",
                isOn: Binding(get: { state.dockSupport != .off }, set: { send(.setDockSupport($0)) }))
            .accessibilityHint("Finds the Dock exactly using Accessibility.")
            if state.dockSupport == .estimated {
                LabeledContent("Accessibility", value: "Not allowed yet")
                Button("Open Accessibility Settings") {
                    let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
                    if let url = URL(string: pane) { NSWorkspace.shared.open(url) }
                }
            }
        } header: {
            Text("Dock")
        } footer: {
            Note(
                "Without it, snow settles where the Dock usually sits at the bottom of the screen. With it, snow finds the Dock on any side and when it hides, and falls from windows you minimise. macOS asks for Accessibility only when you turn it on."
            )
        }
    }
}

struct WallpaperSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            Toggle(
                "Winter Wallpaper",
                isOn: Binding(get: { state.wallpaper }, set: { send(.setWallpaper($0)) }))
            .disabled(!state.wallpaperAvailable)
            .accessibilityHint("Puts the winter wallpaper on every screen.")
        } header: {
            Text("Wallpaper")
        } footer: {
            Note(
                state.wallpaperAvailable
                    ? "Changes with the time of day. Turning it off puts back the pictures your screens showed before. macOS changes only the current desktop."
                    : "This build has no wallpapers yet.")
        }
    }
}

struct NotRunning: View {
    var body: some View {
        ContentUnavailableView {
            Label("Mistle Isn’t Running", systemImage: "snowflake")
        } description: {
            Text("Settings show here while the snow runs.")
        } actions: {
            if Agent.canLaunch {
                Button("Start Mistle") { Agent.launch() }
            }
        }
    }
}
