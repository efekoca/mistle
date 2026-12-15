import SwiftUI

enum SettingsTab: String, CaseIterable {
    case snow = "Snow"
    case objects = "Objects"
    case wallpaper = "Wallpaper"
    case general = "General"

    static func available(in state: AgentState) -> [Self] {
        allCases.filter {
            $0 != .objects || SnowballControls(state) != nil || state.objectLayer != nil
                || state.snowmanStyle != nil || state.tree != nil
                || state.memory != nil || SnowballRemoval(state) != nil || state.objectsError != nil
                || SnowplowControls(state) != nil || VisitorControls(state) != nil
        }
    }

    func resolved(in tabs: [Self]) -> Self {
        tabs.contains(self) ? self : .snow
    }
}

struct SettingsTabs: View {
    let state: AgentState
    let problem: String?
    @Binding var selection: SettingsTab
    var showTour = false
    var tourGeneration = 0
    var version: AppVersion = .current
    let send: (Command) -> Void
    var finishTour: () -> Void = {}
    let openTour: () -> Void

    @State private var snowballScreen: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let tabs = SettingsTab.available(in: state)
        let current = selection.resolved(in: tabs)
        VStack(spacing: 0) {
            Picker("Settings", selection: Binding(get: { current }, set: { selection = $0 })) {
                ForEach(tabs, id: \.self) { tab in
                    Text(tab.rawValue).tag(tab)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityLabel("Settings")
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 12)
            }
            Divider()
            if showTour {
                TourView(
                    canExploreObjects: tabs.contains(.objects),
                    finish: finishTour,
                    exploreObjects: {
                        selection = .objects
                        finishTour()
                    }
                )
                .id(tourGeneration)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .transition(reduceMotion ? .identity : .opacity)
                Divider()
            }
            Form {
                sections(for: current)
            }
            .formStyle(.grouped)
            .id(current)
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: showTour)
        .onChange(of: tabs, initial: true) { _, available in
            selection = selection.resolved(in: available)
        }
    }

    @ViewBuilder
    private func sections(for tab: SettingsTab) -> some View {
        switch tab {
        case .snow:
            EffectsSection(state: state, send: send)
            SnowSection(state: state, send: send)
            ScreensSection(state: state, send: send)
            WindowsSection(state: state, send: send)
            DockSection(state: state, send: send)
        case .objects:
            let controls = SnowballControls(state, selected: snowballScreen)
            if let warning = state.objectsError {
                Section {
                    Label(warning, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let controls {
                SnowballsSection(controls: controls, selection: $snowballScreen, send: send)
            }
            if let memory = state.memory {
                MemorySection(memory: memory, previewing: state.previewing && state.recipeTrial == nil, send: send)
            }
            if let layer = state.objectLayer {
                ObjectLayerSection(layer: layer, send: send)
            }
            if let style = state.snowmanStyle {
                SnowmanSection(style: style, hasSnowballControls: controls != nil, send: send)
            }
            if let removal = SnowballRemoval(state, screen: controls?.screen) {
                RemoveSnowballsSection(removal: removal, send: send)
            }
            if let tree = state.tree {
                TreeSection(tree: tree, treeSize: state.treeSize, paused: state.paused, send: send)
            }
            PostcardSection(state: state)
            if let code = state.recipe {
                RecipeSection(code: code, trial: state.recipeTrial, send: send)
            }
            VisitorSection(state: state, send: send)
            SnowplowSection(state: state, send: send)
        case .wallpaper:
            WallpaperSection(state: state, send: send)
        case .general:
            GeneralSection(state: state, send: send)
            Section("Tour") {
                HStack {
                    Button(showTour ? "Restart Tour" : "Take the Tour Again", action: openTour)
                        .accessibilityHint("Shows the three-step introduction at the top of Settings.")
                    Spacer()
                }
            }
            PrivacySection()
            AboutSection(version: version)
        }
    }
}

private extension AgentState {
    var hasScreenCounts: Bool { screens.contains { $0.snowballs != nil } }
}

struct SnowballRemoval: Equatable {
    let screen: Screen?
    let empty: Bool
    let offerHere: Bool
    let offerAll: Bool

    init?(_ state: AgentState, screen: Screen? = nil) {
        self.screen = screen
        let none = Snowballs(loose: 0, snowmen: 0)
        if state.hasScreenCounts {
            // Screens turned off in Snow can't be chosen, so only All Screens reaches them.
            offerHere = (screen?.snowballs ?? none) != none
            offerAll = state.screens.contains { $0.key != screen?.key && ($0.snowballs ?? none) != none }
            empty = !offerHere && !offerAll
            return
        }
        offerHere = true
        // v3 added windResting and removeSnowballs together. Counts can still be missing.
        guard state.snowballs != nil || state.windResting != nil else { return nil }
        empty = state.snowballs == none
        let multiple = state.snowballs.map { $0.loose > 1 || $0.snowmen > 1 || ($0.loose > 0 && $0.snowmen > 0) }
        offerAll = state.screens.count > 1 && (multiple ?? true)
    }

    var buttonTitle: String {
        guard let counts = screen?.snowballs, offerHere else { return "Remove Snowballs…" }
        let balls = counts.loose == 1 ? "1 Snowball" : "\(counts.loose) Snowballs"
        let stacks = counts.snowmen == 1 ? "1 Snowman" : "\(counts.snowmen) Snowmen"
        if counts.loose == 0 { return "Remove \(stacks)…" }
        if counts.snowmen == 0 { return "Remove \(balls)…" }
        return "Remove \(balls) and \(stacks)…"
    }

    var message: String {
        let target = !offerHere ? nil : screen.map { "“This Screen” is \($0.name)." }
            ?? "“This Screen” means the screen under your pointer when Mistle receives the request."
        let scope = offerAll ? "“All Screens” includes disconnected screens." : nil
        return [target, scope, "Your trees stay in place."].compactMap { $0 }.joined(separator: " ")
    }
}

private struct RemoveSnowballsSection: View {
    let removal: SnowballRemoval
    let send: (Command) -> Void
    @State private var confirming = false

    var body: some View {
        Section {
            Button(removal.buttonTitle, role: .destructive) { confirming = true }
                .disabled(removal.empty)
                .onChange(of: removal) { confirming = false }
                .confirmationDialog(
                    "Remove snowballs and snowmen?", isPresented: $confirming, titleVisibility: .visible
                ) {
                    if removal.offerHere {
                        Button("Remove from This Screen", role: .destructive) {
                            send(.removeSnowballs(all: false, screen: removal.screen?.key))
                        }
                    }
                    if removal.offerAll {
                        Button("Remove from All Screens", role: .destructive) { send(.removeSnowballs(all: true)) }
                    }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text(removal.message)
                }
        }
    }
}

struct SnowballControls: Equatable {
    let screens: [Screen]
    let screen: Screen?
    let hint: String?
    let canMake: Bool
    let canStack: Bool
    let canSeparate: Bool
    let makeHint: String
    let stackHint: String
    let separateHint: String

    static func hint(for snowballs: Snowballs?) -> String? {
        guard let snowballs else { return nil }
        if snowballs.snowmen > 0 {
            return "Lift the top ball off a snowman to take it apart."
        }
        switch snowballs.loose {
        case ...0:
            return "Press Make a Snowball to drop one on your desktop."
        case 1:
            return "Roll it through snow to grow it, then make a second snowball."
        default:
            return "Drop one snowball onto another, or press Stack Snowballs."
        }
    }

    private static func choices(_ screens: [Screen]) -> [Screen] {
        screens.filter(\.on).map { display in
            // Number twins by key so changing the main display doesn't swap their names.
            let earlier = screens.count { $0.name == display.name && $0.key < display.key }
            var named = display
            if earlier > 0 { named.name += " (\(earlier + 1))" }
            return named
        }
    }

    init?(_ state: AgentState, selected: String? = nil) {
        let scoped = state.hasScreenCounts
        guard scoped || state.snowballs != nil else { return nil }
        screens = scoped ? Self.choices(state.screens) : []
        screen = screens.first { $0.key == selected } ?? screens.first
        let counts = scoped ? screen?.snowballs : state.snowballs
        let reason: String?
        if state.paused {
            reason = "Resume effects first."
        } else if !state.screens.isEmpty && !state.screens.contains(where: \.on) {
            reason = "Turn on a display in Snow first."
        } else if let paused = screen?.pausedReason, !paused.isEmpty {
            reason = paused
        } else if counts == nil {
            reason = "Waiting for snowball counts."
        } else {
            reason = nil
        }
        let loose = counts?.loose ?? 0
        let snowmen = counts?.snowmen ?? 0
        // A snowman holds two or three balls. The agent checks the exact 24-ball limit.
        let full = scoped && loose + 2 * snowmen >= 24
        canMake = reason == nil && !full
        canStack = reason == nil && (loose >= 2 || (loose >= 1 && snowmen > 0))
        canSeparate = reason == nil && snowmen > 0
        hint = reason ?? Self.hint(for: counts)
        let target = screen?.name ?? "the screen under the pointer"
        makeHint = reason ?? (full ? "This display is full." : "Drops a snowball on \(target).")
        stackHint = reason ?? (canStack ? "Stacks snowballs on \(target)." : "Make two snowballs on \(target) first.")
        separateHint = reason ?? (canSeparate ? "Lifts the top ball on \(target)." : "Build a snowman on \(target) first.")
    }
}

private struct SnowballsSection: View {
    let controls: SnowballControls
    @Binding var selection: String?
    let send: (Command) -> Void

    var body: some View {
        Section {
            if controls.screens.count > 1, let screen = controls.screen {
                Picker("Screen", selection: Binding(get: { screen.key }, set: { selection = $0 })) {
                    ForEach(controls.screens) { display in
                        Text(display.name).tag(display.key)
                    }
                }
                .pickerStyle(.menu)
                .accessibilityHint("Chooses a screen for snowball actions.")
            }
            VStack(alignment: .leading, spacing: 8) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        makeButton
                        stackButton
                        separateButton
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        makeButton
                        HStack(spacing: 8) {
                            stackButton
                            separateButton
                        }
                    }
                }
                if let hint = controls.hint {
                    Note(hint)
                }
            }
        } header: {
            Text("Snowballs")
        }
        .onChange(of: controls.screen?.key, initial: true) { _, key in selection = key }
    }

    private var makeButton: some View {
        Button("Make a Snowball") { send(.makeSnowball(screen: controls.screen?.key)) }
            .disabled(!controls.canMake)
            .accessibilityHint(controls.makeHint)
    }

    private var stackButton: some View {
        Button("Stack Snowballs") { send(.stackSnowballs(screen: controls.screen?.key)) }
            .disabled(!controls.canStack)
            .accessibilityHint(controls.stackHint)
    }

    private var separateButton: some View {
        Button("Take Apart") { send(.separateSnowman(screen: controls.screen?.key)) }
            .disabled(!controls.canSeparate)
            .accessibilityHint(controls.separateHint)
    }
}

private struct ObjectLayerSection: View {
    let layer: ObjectLayer
    let send: (Command) -> Void

    private var note: String {
        switch layer {
        case .behind:
            "The tree, snowballs and snowmen stay behind app windows."
        case .moving:
            "Dragging the tree, a snowball or a snowman brings it in front of windows. Thrown snowballs stay there until they land."
        case .front:
            "The tree, snowballs and snowmen stay in front of app windows. Click one to grab it."
        }
    }

    var body: some View {
        Section {
            Picker("Window Layer", selection: Binding(
                get: { layer }, set: { if $0 != layer { send(.setObjectLayer($0)) } }
            )) {
                ForEach(ObjectLayer.allCases, id: \.self) { choice in
                    Text(choice.title).tag(choice)
                }
            }
            .pickerStyle(.segmented)
            .controlSize(.small)
            .accessibilityHint("Sets when the tree, snowballs and snowmen appear in front of windows on every screen.")
        } footer: {
            Note("\(note) Dock icons stay on top. Hesper and the snowplow pass over windows without blocking clicks.")
        }
    }
}

private struct SnowmanSection: View {
    let style: SnowmanStyle
    let hasSnowballControls: Bool
    let send: (Command) -> Void

    private var hint: String {
        switch style {
        case .plain: "All snowmen are plain stacks of snowballs."
        case .topHat: "All snowmen wear a snow-dusted top hat and a red scarf."
        case .beanie: "All snowmen wear a blue beanie and a blue scarf."
        }
    }

    var body: some View {
        Section {
            Picker("Snowman", selection: Binding(
                get: { style }, set: { if $0 != style { send(.setSnowmanStyle($0)) } }
            )) {
                ForEach(SnowmanStyle.allCases, id: \.self) { choice in
                    Text(choice.title).tag(choice)
                }
            }
            .pickerStyle(.segmented)
            .controlSize(.small)
            .accessibilityHint(hint)
            .help(hint)
        } footer: {
            Note(
                hasSnowballControls
                    ? "Stack up to three snowballs. This style applies to all snowmen."
                    : "Choose Make a Snowball in the menu bar. Roll it through snow to grow it, and drop one snowball onto another to stack up to three. Lift the top ball to take them apart. This style applies to all snowmen."
            )
        }
    }
}
