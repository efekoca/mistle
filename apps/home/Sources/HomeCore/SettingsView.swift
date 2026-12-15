// The settings window. Every control sends a command and shows what the agent says back, so the
// window and the menu bar always agree.

import AppKit
import ServiceManagement
import SwiftUI

public struct SettingsView: View {
    let agent: Agent
    let openTour: () -> Void

    @State private var selection: SettingsTab = .snow

    public init(agent: Agent, openTour: @escaping () -> Void) {
        self.agent = agent
        self.openTour = openTour
    }

    public var body: some View {
        Group {
            if let state = agent.state {
                SettingsTabs(state: state, problem: agent.problem, selection: $selection,
                             send: agent.send, openTour: openTour)
            } else if let version = agent.incompatibleVersion {
                ContentUnavailableView {
                    Label("Mistle Version Mismatch", systemImage: "exclamationmark.triangle")
                } description: {
                    Text("The running agent uses protocol v\(version). Home needs v\(protocolVersion). Quit Mistle from the menu bar and reopen it from the same app bundle as Home.")
                }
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

    private var note: String? {
        var parts: [String] = []
        if state.fps == 60 {
            parts.append("60 fps uses more battery.")
        }
        if state.powerSaving {
            parts.append("Power saver is active: snowfall is reduced on battery, Low Power Mode, or high temperature.")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }

    var body: some View {
        Section {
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
            if let mode = state.flakeMode {
                SnowflakeControls(mode: mode, size: state.flakeSize, send: send)
            }
            Picker(
                "Wind",
                selection: Binding(get: { state.wind }, set: { send(.setWind($0)) })
            ) {
                ForEach(state.winds, id: \.self) { Text($0) }
            }
            Picker(
                "Frame Rate",
                selection: Binding(get: { state.fps }, set: { send(.setFps($0)) })
            ) {
                ForEach(state.frameRates, id: \.self) { rate in
                    Text("\(rate) fps").tag(rate)
                }
            }
            .accessibilityHint("Sets how often snow updates each second.")
        } header: {
            Text("Snow")
        } footer: {
            if let note { Note(note) }
        }
    }
}

private struct SnowflakeControls: View {
    let mode: FlakeMode
    let size: FlakeSize?
    let send: (Command) -> Void

    private let styleHint = "Natural uses only soft flakes. Subtle adds a few crystals. Rich makes the crystals stand out."

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("Snowflake Style", selection: Binding(
                get: { mode }, set: { if $0 != mode { send(.setFlakeMode($0)) } }
            )) {
                ForEach(FlakeMode.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .accessibilityHint(styleHint)
            .help(styleHint)

            if let size {
                let sizeHint = mode == .natural
                    ? "Choose Subtle or Rich to adjust crystal size."
                    : "Changes the size of crystals only."
                Picker("Crystal Size", selection: Binding(
                    get: { size }, set: { if mode != .natural && $0 != size { send(.setFlakeSize($0)) } }
                )) {
                    ForEach(FlakeSize.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .disabled(mode == .natural)
                .accessibilityHint(sizeHint)
                .help(sizeHint)
            }
            Note(styleHint)
        }
        .pickerStyle(.segmented)
        .controlSize(.small)
        .labeledContentStyle(CompactRow())
    }

    private struct CompactRow: LabeledContentStyle {
        func makeBody(configuration: Configuration) -> some View {
            HStack(spacing: 0) {
                configuration.label.font(.body)
                Spacer(minLength: 6)
                configuration.content.fixedSize()
            }
        }
    }
}

struct SnowplowControls {
    let automatic: Bool
    let status: String?

    init?(_ state: AgentState) {
        guard let automatic = state.snowplowAuto, let running = state.snowplowRunning else { return nil }
        self.automatic = automatic
        if state.paused {
            status = "Resume snowfall to run the snowplow."
        } else if state.hesperRunning == true && state.hesperAvailable != nil {
            status = "Wait for Hesper to finish visiting."
        } else if state.snowplowAvailable == false {
            status = "Waiting for snow on an active display."
        } else {
            status = running ? "Running…" : nil
        }
    }

    var runHint: String { status ?? "Pushes settled snow on each enabled screen." }
}

struct SnowplowSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let controls = SnowplowControls(state) {
            Section {
                HStack {
                    Button("Run Snowplow") { send(.runSnowplow) }
                        .disabled(controls.status != nil)
                        .accessibilityHint(controls.runHint)
                    if let status = controls.status { Note(status) }
                }
                Toggle("Run Automatically", isOn: Binding(
                    get: { controls.automatic }, set: { send(.setSnowplowAuto($0)) }))
                    .accessibilityLabel("Run Snowplow Automatically")
                    .accessibilityHint("Runs every 12 minutes of snowfall unless Reduce Motion or power saving is on.")
            } header: {
                Text("Snowplow")
            } footer: {
                Note("The plow clears the top of the Dock or the bottom of the screen. It runs automatically every 12 minutes of snowfall when enabled. Reduce Motion and power saving pause automatic runs.")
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

struct GeneralSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            Toggle(
                "Launch at Login",
                isOn: Binding(get: { state.launchAtLogin }, set: { send(.setLaunchAtLogin($0)) }))
            .disabled(!state.launchAtLoginAvailable || state.launchAtLoginRequiresApproval == true)
            .accessibilityHint("Starts Mistle automatically when you sign in.")
        } header: {
            Text("General")
        } footer: {
            if state.launchAtLoginRequiresApproval == true {
                Note("macOS needs your approval. Turn on Mistle in System Settings under Login Items.")
                Button("Open Login Items") { SMAppService.openSystemSettingsLoginItems() }
            } else {
                Note(
                    state.launchAtLoginAvailable
                        ? "Starts Mistle automatically when you sign in to macOS."
                        : "Available when Mistle runs from its app bundle.")
            }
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
