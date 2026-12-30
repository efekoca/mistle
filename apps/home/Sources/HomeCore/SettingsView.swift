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
        let base = state.status.components(separatedBy: ". ").first ?? state.status
        if (!state.screens.isEmpty && state.screens.allSatisfy { !$0.on })
            || base == "Off on every screen"
        {
            return tr("Turn on a display in Snow.")
        }
        switch base {
        case "Paused for game":
            return tr("Paused while a game is active.")
        case "Paused for thermal limit":
            return tr("Paused while this Mac cools down.")
        case "Paused for full screen":
            return tr("Paused while an app is in full screen.")
        case "Paused for Mission Control":
            return tr("Paused during Mission Control.")
        case "Starting":
            return tr("Waiting for displays to start.")
        case "Paused":
            return tr("Effects are paused on every display.")
        default:
            return tr("Waiting for snow on an active display.")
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
        @Bindable var agent = agent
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
                NotRunning(
                    start: { agent.start() },
                    retry: agent.canRetry ? { agent.retry() } : nil
                )
            }
        }
        .environment(agent)
        .sheet(item: $agent.removal) { flow in
            RemovalSheet(flow: flow, agent: agent)
        }
        .frame(width: HomeWindow.width)
        // Fill the title-bar area before applying the window's minimum height.
        // Otherwise a short status view leaves the window background exposed.
        .frame(maxHeight: .infinity)
        .homeStyle()
        .ignoresSafeArea(.container, edges: .top)
        .frame(minHeight: HomeWindow.minHeight, idealHeight: HomeWindow.idealHeight, maxHeight: .infinity)
    }
}

struct EffectsSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        let controls = BreakControls(state)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                EolinMark(size: 72)
                AdaptiveRow {
                    VStack(alignment: .leading, spacing: 0) {
                        Note(tr("Status"))
                        Text(state.status.components(separatedBy: ". ").map { tr($0) }.joined(separator: ". "))
                            .homeFont(18, .bold).kerning(-0.4)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                } actions: {
                    Toggle(label: tr("Enable Effects"), isOn: Binding(
                        get: { !state.paused }, set: { send(.setPaused(!$0)) }))
                        .homeFont(12, .medium)
                        .fixedSize()
                        .accessibilityHint(state.breakUntilMs == nil
                            ? tr("Pauses or resumes effects on every display without changing your wallpaper.")
                            : tr("Turning effects on ends this break and clears any manual pause."))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 4)
            .padding(.leading, 8)
            .padding(.trailing, 16)
            .headerWash()

            if controls != nil || state.paused || state.pausedManually == true {
                VStack(alignment: .leading, spacing: 8) {
                    if let controls { BreakRow(controls: controls, send: send) }
                    if state.pausedManually == true {
                        Note(tr("Effects stay paused after the break. Use Enable Effects to resume now."))
                    } else if state.paused {
                        Note(tr("Effects are hidden on every display. Your wallpaper stays as set."))
                    }
                }
                .padding(.top, 12)
                .padding([.horizontal, .bottom], 16)
            }
        }
        .clipShape(.rect(cornerRadius: 12))
        .raisedCard()
    }
}

struct SnowSection: View {
    static var restingWindNote: String { tr("The breeze rises and settles through the day and stays steady on battery, in Low Power Mode or with Reduce Motion. Choose a wind, or keep this one steady.") }
    static var steadyWindNote: String { tr("Your wind stays the same all day.") }
    static var automaticNote: String { tr("Snow and wind come and go by themselves, with clear spells between. Choosing a density or a wind turns this off.") }

    let state: AgentState
    let send: (Command) -> Void

    private var automatic: Bool { state.automaticWeather == true }

    private var note: String? {
        var parts: [String] = []
        if state.fps == 60 {
            parts.append(tr("60 fps uses more battery."))
        }
        if state.powerSaving {
            parts.append(tr("Snowfall is lighter to save power while your Mac is on battery, in Low Power Mode or hot."))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }

    var body: some View {
        Card(spacing: 12) {
            Heading(tr("Snow"))
            if let snowfall = state.snowfall {
                VStack(alignment: .leading, spacing: 4) {
                    Toggle(isOn: Binding(get: { snowfall }, set: { send(.setSnowfall($0)) })) {
                        HStack(spacing: 8) {
                            HomeIcon("fall").foregroundStyle(Color.soft)
                            Text(label: tr("Snowfall"))
                        }
                    }
                    .accessibilityHint(tr("Stops the falling snow and keeps everything else on the desktop."))
                    Toggle(isOn: Binding(get: { automatic }, set: { send(.setAutomaticWeather($0)) })) {
                        HStack(spacing: 8) {
                            HomeIcon("weather").foregroundStyle(Color.soft)
                            Text(label: tr("Automatic"))
                        }
                    }
                    .accessibilityHint(Self.automaticNote)
                    Note(Self.automaticNote)
                }
                .padding(.bottom, 4)
            }
            VStack(alignment: .leading, spacing: 8) {
                Text(label: tr("Density")).fontWeight(.medium).frame(minHeight: 20).accessibilityHidden(true)
                Segments(label: tr("Density"), choices: state.densities, title: { tr($0) }, kind: .density,
                         selection: Binding(get: { automatic ? "" : state.density }, set: { send(.setDensity($0)) }))
            }
            if let mode = state.flakeMode {
                SnowflakeControls(mode: mode, size: state.flakeSize, send: send).padding(.top, 4)
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text(label: tr("Wind")).fontWeight(.medium).accessibilityHidden(true)
                    Spacer()
                    if automatic {
                        EmptyView()
                    } else if state.windResting == true {
                        // Older agents can only keep a chosen wind, at full strength.
                        Button(label: tr("Keep Steady")) { send(state.windHeld == nil ? .setWind(state.wind) : .holdWind) }
                            .accessibilityHint(tr("Keeps the breeze as it is now, all day."))
                    } else if state.windResting == false && !state.previewing {
                        Button(label: tr("Let It Rest")) { send(.restWind) }
                            .accessibilityHint(tr("Returns to a breeze that rises and settles through the day."))
                    }
                }
                Segments(label: tr("Wind"), choices: state.winds, title: { tr($0) }, kind: .wind,
                         selection: Binding(get: { automatic ? "" : state.wind }, set: { send(.setWind($0)) }))
                if automatic {
                    EmptyView()
                } else if state.windResting == true {
                    Note(Self.restingWindNote)
                } else if state.windResting == false && !state.previewing {
                    Note(Self.steadyWindNote)
                }
            }
            ChoiceRow(label: tr("Frame Rate"), choices: state.frameRates, title: { tr("{0} fps", $0) },
                      selection: Binding(get: { state.fps }, set: { send(.setFps($0)) }))
                .accessibilityHint(tr("Sets how often snow updates each second."))
                .padding(.top, 12).topRule()
            if let note { Note(note) }
        }
    }
}

private struct SnowflakeControls: View {
    let mode: FlakeMode
    let size: FlakeSize?
    let send: (Command) -> Void

    private var styleHint: String { tr("Natural uses only soft flakes. Subtle adds a few crystals. Rich makes the crystals stand out.") }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ChoiceRow(label: tr("Snowflake Style"), choices: FlakeMode.allCases, title: \.title, selection: Binding(
                get: { mode }, set: { if $0 != mode { send(.setFlakeMode($0)) } }
            ))
            .accessibilityHint(styleHint)
            .help(styleHint)

            if let size {
                let sizeHint = mode == .natural
                    ? tr("Choose Subtle or Rich to adjust crystal size.")
                    : tr("Changes the size of crystals only.")
                ChoiceRow(label: tr("Crystal Size"), choices: FlakeSize.allCases, title: \.title, selection: Binding(
                    get: { size }, set: { if mode != .natural && $0 != size { send(.setFlakeSize($0)) } }
                ))
                .disabled(mode == .natural)
                .accessibilityHint(sizeHint)
                .help(sizeHint)
            }
            Note(mode == .natural && size != nil
                ? tr("Natural uses only soft flakes. Choose Subtle or Rich to adjust crystal size.")
                : styleHint)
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
            status = tr("Resume effects to run the snowplow.")
        } else if state.hesperRunning == true && state.hesperAvailable != nil {
            status = tr("Wait for Hesper to finish visiting.")
        } else if state.snowplowAvailable == false {
            status = DisplayAvailability.unavailableReason(in: state)
        } else {
            status = running ? tr("Running…") : nil
        }
    }

    var runHint: String { status ?? tr("Pushes settled snow on each enabled screen.") }
}

struct SnowplowSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let controls = SnowplowControls(state) {
            Card(spacing: 4) {
                ActivityHeader(title: tr("Snowplow"), icon: "tile-plow", note: controls.status,
                               muted: controls.status != nil) {
                    Button(label: tr("Run Snowplow")) { send(.runSnowplow) }
                        .disabled(controls.status != nil)
                        .accessibilityHint(controls.runHint)
                }
                Toggle(label: tr("Run Automatically"), isOn: Binding(
                    get: { controls.automatic }, set: { send(.setSnowplowAuto($0)) }))
                    .accessibilityLabel(tr("Run Snowplow Automatically"))
                    .accessibilityHint(tr("Runs after every 12 minutes of snow. Waits while Mistle saves power or Reduce Motion is on."))
                    .padding(.top, 12).topRule().padding(.top, 8)
                Note(tr("The plow clears the top of the Dock or the bottom of the screen after every 12 minutes of snow, and takes snowballs and snowmen in its way along. It waits while Mistle saves power or Reduce Motion is on."))
            }
        }
    }
}

struct ScreensSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Card(spacing: 0) {
            Heading(tr("Screens")).padding(.bottom, 4)
            ForEach(state.namedScreens) { screen in
                Toggle(isOn: Binding(get: { screen.on }, set: { send(.setScreen(key: screen.key, on: $0)) })) {
                    HStack(spacing: 12) {
                        HomeIcon(screen.name.hasPrefix("Built-in") ? "retina" : "studio", 40, 32, template: false)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(screen.name)
                            if screen.on, let reason = screen.pausedReason, !reason.isEmpty { Note(reason) }
                        }
                    }
                }
                .accessibilityHint(tr("Shows snow on this screen."))
                .frame(minHeight: 48)
                .topRule(screen.key != state.screens.first?.key)
            }
            Note(tr("Each screen keeps its snow while it’s off.")).padding(.top, 4)
        }
    }
}

struct WindowSnowEdit: Hashable {
    /// Where the knob is. It rests between two steps only while it is dragged.
    private(set) var position: Double?
    private var dragging = false

    func percent(saved: Int) -> Int {
        position.map { Int(($0 / 5).rounded()) * 5 } ?? saved
    }

    /// Every new step goes out at once, so that the snow changes along with the knob.
    mutating func move(to position: Double, saved: Int) -> Command? {
        let before = percent(saved: saved)
        self.position = position
        let percent = percent(saved: saved)
        if !dragging { self.position = Double(percent) }
        return percent == before ? nil : .setWindowSnow(percent)
    }

    mutating func editingChanged(_ editing: Bool, saved: Int) {
        dragging = editing
        if !editing { position = Double(percent(saved: saved)) }
    }

    mutating func settle() {
        if !dragging { position = nil }
    }
}

private struct ReadingComfort: View {
    let saved: Int
    let send: (Command) -> Void
    @State private var edit = WindowSnowEdit()

    private var note: String {
        switch edit.percent(saved: saved) {
        case 0: tr("Snow disappears in front of your windows and stays full on the desktop.")
        case 100: tr("Snow is as bright in front of your windows as on the desktop.")
        default: tr("Snow fades in front of your windows and stays full on the desktop.")
        }
    }

    private func move(to position: Double) {
        if let command = edit.move(to: min(max(position, 0), 100), saved: saved) { send(command) }
    }

    private func press(_ change: Int) -> KeyPress.Result {
        move(to: Double(edit.percent(saved: saved) + change))
        return .handled
    }

    var body: some View {
        let percent = edit.percent(saved: saved)
        let knob = Binding(get: { edit.position ?? Double(saved) }, set: { move(to: $0) })
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(label: tr("Reading Comfort"))
                Spacer()
                Text(label: tr("{0}%", percent)).monospacedDigit()
            }
            .accessibilityHidden(true)
            VStack(spacing: 0) {
                // A step would draw a row of tick marks here, and without one the system moves by 10.
                Slider(value: knob, in: 0...100) { edit.editingChanged($0, saved: saved) }
                    .labelsHidden()
                    .controlSize(.small)
                    .onKeyPress(keys: [.leftArrow, .downArrow]) { _ in press(-5) }
                    .onKeyPress(keys: [.rightArrow, .upArrow]) { _ in press(5) }
                    .accessibilityRepresentation {
                        Slider(value: knob, in: 0...100, step: 5)
                            .accessibilityLabel(tr("Reading Comfort"))
                            .accessibilityValue(tr("{0} percent", percent))
                            .accessibilityHint(tr("Sets how much snow shows in front of windows on every screen."))
                    }
                HStack {
                    Note(tr("No Snow"))
                    Spacer()
                    Note(tr("Full Snow"))
                }
                .accessibilityHidden(true)
            }
            Note(note).padding(.top, 4)
        }
        // Answers to earlier steps still arrive after the last one and must not move the knob.
        .task(id: [edit, saved] as [AnyHashable]) {
            try? await Task.sleep(for: .milliseconds(500))
            if !Task.isCancelled { edit.settle() }
        }
    }
}

struct WindowsSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Card(spacing: 4) {
            Heading(tr("Windows")).padding(.bottom, 4)
            if let snow = state.windowSnow { ReadingComfort(saved: snow, send: send).padding(.top, 6) }
            let divided = state.windowSnow != nil
            Toggle(isOn: Binding(get: { state.keepWindowsClean }, set: { send(.setKeepWindowsClean($0)) })) {
                HStack(spacing: 8) {
                    HomeIcon("window").foregroundStyle(Color.soft)
                    Text(label: tr("Keep Windows Clean"))
                }
            }
            .accessibilityHint(tr("Snow stops settling on windows."))
            .padding(.top, divided ? 12 : 0).topRule(divided).padding(.top, divided ? 8 : 0)
            Note(tr("Snow falls off your windows. New snow settles on the Dock and the bottom of the screen instead."))
        }
    }
}

struct DockSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Card(spacing: 4) {
            Heading(tr("Dock")).padding(.bottom, 4)
            Toggle(isOn: Binding(get: { state.dockSupport != .off }, set: { send(.setDockSupport($0)) })) {
                HStack(spacing: 8) {
                    HomeIcon("dock").foregroundStyle(Color.soft)
                    Text(label: tr("Dock Support"))
                }
            }
            .accessibilityHint(tr("Finds the Dock exactly using Accessibility."))
            if state.dockSupport == .estimated {
                AdaptiveRow {
                    Text(label: tr("Accessibility: Not allowed yet")).homeFont(12).foregroundStyle(Color.soft).fixedSize(horizontal: false, vertical: true)
                } actions: {
                    SettingsLink(title: tr("Open Accessibility Settings")) {
                        let pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
                        if let url = URL(string: pane) { NSWorkspace.shared.open(url) }
                    }
                }
                .frame(minHeight: 48).topRule().padding(.bottom, 4)
            }
            Note(tr("Without it, snow settles where the Dock usually sits at the bottom of the screen. With it, snow finds the Dock on any side and when it hides, and falls from windows you minimize. macOS asks for Accessibility only when you turn it on."))
        }
    }
}

struct GeneralSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        Card(spacing: 4) {
            Heading(tr("General")).padding(.bottom, 4)
            if let language = state.language {
                ChoiceRow(label: tr("Language"), choices: Language.allCases, title: \.title, selection: Binding(
                    get: { language }, set: { if $0 != language { send(.setLanguage($0)) } }
                ))
                .padding(.bottom, 8)
            }
            Toggle(label: tr("Launch at Login"), isOn: Binding(
                get: { state.launchAtLogin }, set: { send(.setLaunchAtLogin($0)) }))
                .disabled(!state.launchAtLoginAvailable || state.launchAtLoginRequiresApproval == true)
                .accessibilityHint(tr("Starts Mistle automatically when you sign in."))
            if state.launchAtLoginRequiresApproval == true {
                Note(tr("macOS needs your approval. Turn on Mistle in System Settings under Login Items."))
                SettingsLink(title: tr("Open Login Items")) { SMAppService.openSystemSettingsLoginItems() }
                    .padding(.top, 8)
            } else {
                Note(state.launchAtLoginAvailable
                     ? tr("Starts Mistle automatically when you sign in to macOS.")
                     : tr("Available when Mistle runs from its app bundle."))
            }
        }
    }
}

struct UpdatesSection: View {
    let updates: Updates
    let send: (Command) -> Void

    var body: some View {
        Card(spacing: 8) {
            Heading(tr("Updates"))
            Toggle(label: tr("Check for Updates Automatically"), isOn: Binding(
                get: { updates.automatic }, set: { send(.setAutomaticChecks($0)) }))

            if let version = updates.availableVersion {
                Text(label: tr("Mistle {0} is available.", version)).fontWeight(.medium)
            }
            HStack {
                if let ms = updates.lastCheckMs {
                    let date = Date(timeIntervalSince1970: Double(ms) / 1000)
                    let style = Date.FormatStyle(date: .abbreviated, time: .shortened).locale(Language.spoken.locale)
                    Note(tr("Last checked {0}", date.formatted(style)))
                } else {
                    Note(tr("No checks yet."))
                }
                Spacer()
                Button(label: updates.availableVersion == nil ? tr("Check Now") : tr("Install Update…")) { send(.checkForUpdates) }
                    .disabled(!updates.canCheck)
            }
        }
    }
}

struct PrivacySection: View {
    let cat: String?
    let hasUpdates: Bool
    var items: [(icon: String, title: String, detail: String)] { [
        ("layout", tr("Window layout"), tr("Positions, sizes and app names. Never titles or contents.")),
        ("pointer", tr("Pointer position"), tr("Used to brush snow piles and grab desktop objects.")),
        ("mouse", tr("Mouse button timing"), tr("Mistle notices when the left mouse button goes down, so it can follow a window you drag. Your click still goes to the app.")),
        ("window", tr("Frontmost app"), tr("Used to pause automatically for games and full-screen apps.")),
        ("battery", tr("Power and thermal state"), tr("Used to reduce snowfall on battery, Low Power Mode, or high temperature.")),
        ("timer", tr("Local time"), tr("Used for time-of-day winter scenes.")),
        ("idle", tr("Idle time"),
         cat.map { tr("Used to time Hesper’s visits and keep {0} calm while you work.", $0) }
             ?? tr("Used to time Hesper’s visits and keep the cat calm while you work.")),
        ("microphone", tr("Microphone status"),
         cat.map { tr("Checked only while the purr is on, so {0} stays quiet during calls. Mistle never listens.", $0) }
             ?? tr("Checked only while the purr is on, so the cat stays quiet during calls. Mistle never listens.")),
    ] }

    var body: some View {
        Card(spacing: 0) {
            Heading(tr("What Mistle Uses")).padding(.bottom, 4)
            ForEach(items, id: \.title) { item in
                HStack(alignment: .top, spacing: 8) {
                    HomeIcon(item.icon).foregroundStyle(Color.soft).frame(width: 20, height: 20)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(item.title).fontWeight(.medium).frame(minHeight: 20)
                        Note(item.detail)
                    }
                }
                .accessibilityElement(children: .combine)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 12)
                .topRule(item.title != items.first?.title)
            }
            HStack(alignment: .top, spacing: 8) {
                HomeIcon("privacy").foregroundStyle(Color.accent).frame(width: 20, height: 20)
                VStack(alignment: .leading, spacing: 4) {
                    Text(label: tr("No screen recording and no keyboard monitoring."))
                        .homeFont(11, .semibold).frame(minHeight: 16)
                    Note(tr("Optional Dock Support uses Accessibility only if you turn it on."))
                    if hasUpdates {
                        Note(tr("Mistle checks for updates once a day. You can turn this off in Updates. No personal data is sent."))
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .headerWash(from: .well)
            .topRule()
            .clipShape(.rect(bottomLeadingRadius: 12, bottomTrailingRadius: 12))
            .padding([.horizontal, .bottom], -16)
        }
    }
}

struct AboutSection: View {
    let version: AppVersion

    var body: some View {
        Card {
            Heading(tr("About"))
            HStack {
                Text(label: tr("Version"))
                Spacer()
                Text(version.displayString).homeFont(12).foregroundStyle(Color.soft).textSelection(.enabled)
            }
            .frame(minHeight: 24)
        }
    }
}

struct Connecting: View {
    var body: some View {
        ContentUnavailableView {
            VStack(spacing: 12) {
                EolinIcon(sleeping: false, size: 36)
                    .foregroundStyle(Color.accent)
                Text(label: tr("Connecting to Mistle…"))
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Color.ink)
            }
        } description: {
            VStack(spacing: 10) {
                Text(label: tr("Checking for Mistle on this Mac."))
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
            Label(tr("Mistle Version Mismatch"), systemImage: "exclamationmark.triangle")
                .typesettingLanguage(Language.spoken.locale.language)

        } description: {
            VStack(spacing: 6) {
                Text(label: tr("Quit Mistle from the menu bar, then reopen the updated app."))
                Text(label: tr("Agent protocol v{0}, Home protocol v{1}", agentVersion, protocolVersion))
                    .font(.caption)
                    .foregroundStyle(Color.soft)
                    .textSelection(.enabled)
            }
        }
    }
}

struct NotRunning: View {
    var start: (() -> Void)? = nil
    var retry: (() -> Void)? = nil

    var body: some View {
        ContentUnavailableView {
            VStack(spacing: 12) {
                EolinIcon(sleeping: true, size: 36)
                    .foregroundStyle(Color.soft)
                Text(label: tr("Mistle Isn’t Running"))
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Color.ink)
            }
        } description: {
            Text(label: tr("Settings appear here while Mistle is running."))
        } actions: {
            if Agent.canLaunch {
                Button(label: tr("Start Mistle")) {
                    if let start {
                        start()
                    } else {
                        Agent.launch()
                        retry?()
                    }
                }
                .buttonStyle(HomeButton(primary: true))
            }
            if let retry {
                Button(label: tr("Try Again"), action: retry)
            }
        }
    }
}
