// The settings window. Every control sends a command and shows what the agent says back, so the
// window and the menu bar always agree.

import AppKit
import ServiceManagement
import SwiftUI

public struct AppVersion: Equatable, Sendable {
    public static let fallback = AppVersion(version: "0.0.0", build: "dev")

    public let version: String
    public let build: String

    public init(version: String, build: String) {
        self.version = version
        self.build = build
    }

    public static func from(info: [String: Any]?) -> AppVersion {
        let rawVersion = (info?["CFBundleShortVersionString"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let rawBuild = (info?["CFBundleVersion"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let version = rawVersion.flatMap { $0.isEmpty ? nil : $0 } ?? fallback.version
        let build = rawBuild.flatMap { $0.isEmpty ? nil : $0 } ?? fallback.build
        return AppVersion(version: version, build: build)
    }

    public static func from(bundle: Bundle = .main) -> AppVersion {
        // Avoid picking up Xcode or xctest metadata when running outside the app bundle.
        guard bundle.bundleURL.pathExtension == "app",
              bundle.bundleIdentifier?.hasPrefix("app.getmistle.mistle") == true
        else { return fallback }
        return from(info: bundle.infoDictionary)
    }

    public static var current: AppVersion { from() }

    public var displayString: String { "\(version) (\(build))" }
}

enum DisplayAvailability {
    static func unavailableReason(in state: AgentState) -> String {
        let base = state.status.components(separatedBy: " · ").first ?? state.status
        if (!state.screens.isEmpty && state.screens.allSatisfy { !$0.on })
            || base == "Off on every screen"
        {
            return "Turn on a display in Snow."
        }
        switch base {
        case "Paused for game":
            return "Paused while a game is active."
        case "Paused for thermal limit":
            return "Paused while this Mac cools down."
        case "Paused for full screen":
            return "Paused while an app is in full screen."
        case "Paused for Mission Control":
            return "Paused during Mission Control."
        case "Starting":
            return "Waiting for displays to start."
        case "Paused":
            return "Effects are paused on every display."
        default:
            return "Waiting for snow on an active display."
        }
    }
}

public struct SettingsView: View {
    let agent: Agent
    let showTour: Bool
    let version: AppVersion
    let finishTour: () -> Void
    let openTour: () -> Void

    @State private var selection: SettingsTab = .snow
    @State private var tourGeneration = 0

    public init(
        agent: Agent,
        showTour: Bool = false,
        version: AppVersion = .current,
        finishTour: @escaping () -> Void = {},
        openTour: @escaping () -> Void = {}
    ) {
        self.agent = agent
        self.showTour = showTour
        self.version = version
        self.finishTour = finishTour
        self.openTour = openTour
    }

    public var body: some View {
        Group {
            if let state = agent.state {
                SettingsTabs(
                    state: state,
                    problem: agent.problem,
                    selection: $selection,
                    showTour: showTour,
                    tourGeneration: tourGeneration,
                    version: version,
                    send: agent.send,
                    finishTour: finishTour,
                    openTour: {
                        tourGeneration += 1
                        openTour()
                    }
                )
            } else if let incompatible = agent.incompatibleVersion {
                VersionMismatch(agentVersion: incompatible)
            } else if agent.connectionState == .connecting {
                Connecting()
            } else {
                NotRunning(retry: agent.canRetry ? { agent.retry() } : nil)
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

struct EffectsSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Section {
            LabeledContent("Status", value: state.status)
            Toggle(
                "Enable Effects",
                isOn: Binding(get: { !state.paused }, set: { send(.setPaused(!$0)) }))
            .accessibilityHint(state.breakUntilMs == nil
                ? "Pauses or resumes effects on every display without changing your wallpaper."
                : "Turning effects on ends this break and clears any manual pause.")
            if let controls = BreakControls(state) {
                BreakRow(controls: controls, send: send)
            }
        } footer: {
            if state.pausedManually == true {
                Note("Effects stay paused after the break. Use Enable Effects to resume now.")
            } else if state.paused {
                Note("Effects are hidden on every display. Your wallpaper stays as set.")
            }
        }
    }
}

struct SnowSection: View {
    static let restingWindNote = "The breeze rises and settles through the day and stays steady on battery, in Low Power Mode or with Reduce Motion. Choose a wind, or keep this one steady."
    static let steadyWindNote = "Your wind stays the same all day."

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
            Picker(
                "Density",
                selection: Binding(get: { state.density }, set: { send(.setDensity($0)) })
            ) {
                ForEach(state.densities, id: \.self) { Text($0) }
            }
            if let mode = state.flakeMode {
                SnowflakeControls(mode: mode, size: state.flakeSize, send: send)
            }
            VStack(alignment: .leading, spacing: 6) {
                Picker(
                    "Wind",
                    selection: Binding(get: { state.wind }, set: { send(.setWind($0)) })
                ) {
                    ForEach(state.winds, id: \.self) { Text($0) }
                }
                if state.windResting == true {
                    HStack(alignment: .firstTextBaseline) {
                        Note(Self.restingWindNote)
                        Spacer(minLength: 8)
                        // Older agents can only keep a chosen wind, at full strength.
                        Button("Keep Steady") { send(state.windHeld == nil ? .setWind(state.wind) : .holdWind) }
                            .controlSize(.small)
                            .accessibilityHint("Keeps the breeze as it is now, all day.")
                    }
                } else if state.windResting == false && !state.previewing {
                    HStack(alignment: .firstTextBaseline) {
                        Note(Self.steadyWindNote)
                        Spacer(minLength: 8)
                        Button("Let It Rest") { send(.restWind) }
                            .controlSize(.small)
                            .accessibilityHint("Returns to a breeze that rises and settles through the day.")
                    }
                }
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
            Note(mode == .natural && size != nil
                ? "Natural uses only soft flakes. Choose Subtle or Rich to adjust crystal size."
                : styleHint)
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
            status = "Resume effects to run the snowplow."
        } else if state.hesperRunning == true && state.hesperAvailable != nil {
            status = "Wait for Hesper to finish visiting."
        } else if state.snowplowAvailable == false {
            status = DisplayAvailability.unavailableReason(in: state)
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
                    .accessibilityHint("Runs after 12 active minutes per display. Power saving and Reduce Motion stop automatic runs and restart the wait.")
            } header: {
                Text("Snowplow")
            } footer: {
                Note("The plow clears the top of the Dock or the bottom of the screen. Automatic runs happen after 12 active minutes per display; power saving and Reduce Motion stop automatic runs and restart the wait.")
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
                    isOn: Binding(get: { screen.on }, set: { send(.setScreen(key: screen.key, on: $0)) })
                ) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(screen.name)
                        if screen.on, let reason = screen.pausedReason, !reason.isEmpty {
                            Text(reason)
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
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
                "Without it, snow settles where the Dock usually sits at the bottom of the screen. With it, snow finds the Dock on any side and when it hides, and falls from windows you minimize. macOS asks for Accessibility only when you turn it on."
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

struct PrivacySection: View {
    static let items: [(title: String, detail: String)] = [
        ("Window layout", "Positions, sizes, and owner process names—never window titles or contents."),
        ("Pointer position", "Used to brush snow piles and grab desktop objects."),
        ("Mouse button timing", "Left mouse button presses in other apps are observed passively to follow dragged windows—never captured or blocked."),
        ("Frontmost app", "Used to pause automatically for games and full-screen apps."),
        ("Power and thermal state", "Used to reduce snowfall on battery, Low Power Mode, or high temperature."),
        ("Local time", "Used for time-of-day winter scenes."),
        ("Idle time", "Used to time Hesper’s visits."),
    ]

    var body: some View {
        Section {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Self.items, id: \.title) { item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•")
                            .foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                        Text("\(Text(item.title).fontWeight(.medium)): \(item.detail)")
                            .font(.callout)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(.vertical, 2)
        } header: {
            Text("What Mistle Uses")
        } footer: {
            Note("No screen recording and no keyboard monitoring. Optional Dock Support uses Accessibility only if you turn it on. Network access will be used only for updates and licensing (not active yet).")
        }
    }
}

struct AboutSection: View {
    let version: AppVersion

    var body: some View {
        Section("About") {
            LabeledContent("Version") {
                Text(version.displayString)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
        }
    }
}

struct Connecting: View {
    var body: some View {
        ContentUnavailableView {
            VStack(spacing: 12) {
                EolinIcon(sleeping: false, size: 36)
                    .foregroundStyle(.tint)
                Text("Connecting to Mistle…")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(.primary)
            }
        } description: {
            VStack(spacing: 10) {
                Text("Checking for Mistle on this Mac.")
                ProgressView()
                    .controlSize(.small)
                    .accessibilityHidden(true)
            }
        }
    }
}

struct VersionMismatch: View {
    let agentVersion: Int

    var body: some View {
        ContentUnavailableView {
            Label("Mistle Version Mismatch", systemImage: "exclamationmark.triangle")
        } description: {
            VStack(spacing: 6) {
                Text("Quit Mistle from the menu bar, then reopen the updated app.")
                Text("Agent protocol v\(agentVersion) · Home protocol v\(protocolVersion)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
        }
    }
}

struct NotRunning: View {
    var retry: (() -> Void)? = nil

    var body: some View {
        ContentUnavailableView {
            VStack(spacing: 12) {
                EolinIcon(sleeping: true, size: 36)
                    .foregroundStyle(.secondary)
                Text("Mistle Isn’t Running")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(.primary)
            }
        } description: {
            Text("Settings appear here while Mistle is running.")
        } actions: {
            if Agent.canLaunch {
                Button("Start Mistle") {
                    Agent.launch()
                    retry?()
                }
                .buttonStyle(.borderedProminent)
            }
            if let retry {
                Button("Try Again", action: retry)
            }
        }
    }
}
