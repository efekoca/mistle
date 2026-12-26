import SwiftUI

enum SettingsTab: String, CaseIterable {
    case snow = "Snow"
    case objects = "Objects"
    case wallpaper = "Wallpaper"
    case general = "General"

    var icon: String {
        switch self {
        case .snow: "fall"
        case .objects: "objects"
        case .wallpaper: "picture"
        case .general: "settings"
        }
    }

    static func available(in state: AgentState) -> [Self] {
        allCases.filter {
            $0 != .objects || SnowballControls(state) != nil || state.objectLayer != nil
                || state.snowmanStyle != nil || state.tree != nil
                || state.memory != nil || SnowballRemoval(state) != nil || state.objectsError != nil
                || CatControls(state) != nil || VisitorControls(state) != nil || SnowplowControls(state) != nil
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

    var postcard: (AgentState) -> PostcardSection = { PostcardSection(state: $0) }
    var wallpaper: (AgentState, @escaping (Command) -> Void) -> WallpaperSection = {
        WallpaperSection(state: $0, send: $1)
    }
    @State var snowballScreen: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let tabs = SettingsTab.available(in: state)
        let current = selection.resolved(in: tabs)
        VStack(spacing: 0) {
            Text("Mistle").homeFont(13, .semibold).frame(height: 44)
                .accessibilityAddTraits(.isHeader)
            Segments(label: "Settings", choices: tabs, title: \.rawValue, kind: .tabs, icon: \.icon,
                     selection: Binding(get: { current }, set: { selection = $0 }))
                .padding(.horizontal, 12)
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(Color.removal)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 20)
                    .padding(.top, 8)
            }
            if showTour {
                TourView(
                    cat: CatControls(state).map { controls in
                        .init(name: state.catName ?? "the Cat", shown: controls.enabled) { send(.setCatEnabled(true)) }
                    },
                    canExploreObjects: tabs.contains(.objects),
                    finish: finishTour,
                    exploreObjects: {
                        selection = .objects
                        finishTour()
                    }
                )
                .id(tourGeneration)
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .transition(reduceMotion ? .identity : .opacity)
            }
            ScrollView {
                VStack(spacing: 12) { sections(for: current) }
                    .padding([.leading, .bottom], 16)
                    .padding(.top, 12)
                    // As wide as the tabs above, also beside a scroll bar that always shows.
                    .frame(maxWidth: HomeWindow.width - 16)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .id(current)
        }
        .homeStyle()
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
                Card {
                    Label(warning, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .foregroundStyle(Color.soft)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let controls {
                SnowballsSection(controls: controls, selection: $snowballScreen, send: send)
            }
            if let memory = state.memory {
                MemorySection(memory: memory, previewing: state.previewing && state.recipeTrial == nil, send: send)
            }
            let removal = SnowballRemoval(state, screen: controls?.screen)
            if state.objectLayer != nil || state.snowmanStyle != nil || removal != nil {
                Card(spacing: 12) {
                    if let layer = state.objectLayer {
                        ObjectLayerSection(layer: layer, cat: state.catName ?? "the cat", send: send)
                    }
                    if let style = state.snowmanStyle {
                        SnowmanSection(style: style, hasSnowballControls: controls != nil, send: send)
                            .padding(.top, state.objectLayer == nil ? 0 : 12)
                            .topRule(state.objectLayer != nil)
                    }
                    if let removal {
                        if !removal.empty || state.undoSnowballs == nil {
                            RemoveSnowballsSection(removal: removal, send: send)
                        }
                        SnowballUndoRow(state: state, send: send)
                    }
                }
            }
            if let tree = state.tree {
                TreeSection(tree: tree, gifts: state.treeGifts, treeSize: state.treeSize, paused: state.paused, send: send)
            }
            postcard(state)
            if let code = state.recipe {
                RecipeSection(code: code, trial: state.recipeTrial, gifts: state.treeGifts, send: send)
            }
            CatSection(state: state, send: send)
            VisitorSection(state: state, send: send)
            SnowplowSection(state: state, send: send)
        case .wallpaper:
            wallpaper(state, send)
        case .general:
            GeneralSection(state: state, send: send)
            if let updates = state.updates {
                UpdatesSection(updates: updates, send: send)
            }
            CrashReportRow(reportMs: state.crashReportMs, send: send)
            HStack(spacing: 8) {
                EolinMark(size: 60)
                Heading("Tour")
                Spacer()
                Button(showTour ? "Restart Tour" : "Take the Tour Again", action: openTour)
                    .accessibilityHint("Shows the introduction at the top of Settings.")
            }
            .padding(8).padding(.trailing, 8)
            .headerWash().clipShape(.rect(cornerRadius: 12)).raisedCard()
            PrivacySection(cat: state.catName ?? "the cat", hasUpdates: state.updates != nil)
            AboutSection(version: version)
            MaintenanceSection(state: state, send: send)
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
    let total: Snowballs?

    init?(_ state: AgentState, screen: Screen? = nil) {
        self.screen = screen
        total = state.snowballs
        let none = Snowballs(loose: 0, snowmen: 0)
        if state.hasScreenCounts {
            // Screens turned off in Snow and disconnected displays can't be chosen, so only
            // All Screens reaches them.
            let here = screen?.snowballs ?? none
            offerHere = here != none
            let otherConnected = state.screens.contains {
                $0.key != screen?.key && ($0.snowballs ?? none) != none
            }
            let otherTotal = state.snowballs.map {
                $0.loose > here.loose || $0.snowmen > here.snowmen
            } ?? false
            offerAll = otherConnected || otherTotal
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
        Button(role: .destructive) { confirming = true } label: {
            HStack(spacing: 12) {
                HomeIcon("tile-clear", 72, 48, template: false)
                Text(removal.buttonTitle)
            }
        }
        .buttonStyle(HomeButton(wide: true))
        .disabled(removal.empty)
        .onChange(of: removal) { confirming = false }
        .confirmationDialog(
            "Remove snowballs and snowmen?", isPresented: $confirming, titleVisibility: .visible
        ) {
            if removal.offerHere {
                Button("Remove from This Screen", role: .destructive) {
                    send(.removeSnowballs(all: false, screen: removal.screen?.key,
                                          confirmed: removal.screen?.snowballs))
                }
            }
            if removal.offerAll {
                Button("Remove from All Screens", role: .destructive) {
                    send(.removeSnowballs(all: true, confirmed: removal.total))
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(removal.message)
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
        Card {
            Heading("Snowballs")
            if controls.screens.count > 1, let screen = controls.screen {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) {
                        Text("Screen").fixedSize().accessibilityHidden(true)
                        Spacer(minLength: 0)
                        screenPicker(for: screen).fixedSize()
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Screen").accessibilityHidden(true)
                        screenPicker(for: screen)
                    }
                }
                .frame(minHeight: 36)
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    makeButton
                    VStack(spacing: 8) {
                        stackButton
                        separateButton
                    }
                }
                VStack(spacing: 8) {
                    makeButton
                    stackButton
                    separateButton
                }
            }
            .padding(.top, 4)
            if let hint = controls.hint { Note(hint) }
        }
        .onChange(of: controls.screen?.key, initial: true) { _, key in selection = key }
    }

    private func screenPicker(for screen: Screen) -> some View {
        Picker("Screen", selection: Binding(get: { screen.key }, set: { selection = $0 })) {
            ForEach(controls.screens) { display in
                Text(display.name).tag(display.key)
            }
        }
        .pickerStyle(.menu)
        .controlSize(.large)
        .tint(Color.ink)
        .labelsHidden()
        .accessibilityHint("Chooses a screen for snowball actions.")
    }

    private var makeButton: some View {
        Button { send(.makeSnowball(screen: controls.screen?.key)) } label: {
            VStack(spacing: 2) {
                HomeIcon("tile-ball", 72, 48, template: false)
                Text("Make a Snowball")
            }
        }
        .buttonStyle(HomeButton(wide: true, height: 80, radius: 12))
        .disabled(!controls.canMake)
        .accessibilityHint(controls.makeHint)
    }

    private var stackButton: some View {
        Button("Stack Snowballs") { send(.stackSnowballs(screen: controls.screen?.key)) }
            .buttonStyle(HomeButton(wide: true, height: 36))
            .disabled(!controls.canStack)
            .accessibilityHint(controls.stackHint)
    }

    private var separateButton: some View {
        Button("Take Apart") { send(.separateSnowman(screen: controls.screen?.key)) }
            .buttonStyle(HomeButton(wide: true, height: 36))
            .disabled(!controls.canSeparate)
            .accessibilityHint(controls.separateHint)
    }
}

private struct ObjectLayerSection: View {
    let layer: ObjectLayer
    let cat: String
    let send: (Command) -> Void

    private var note: String {
        switch layer {
        case .behind:
            "The tree, snowballs, snowmen and \(cat) stay behind app windows."
        case .moving:
            "Dragging the tree, a snowball or a snowman brings it in front of windows. Thrown snowballs stay there until they land."
        case .front:
            "The tree, snowballs, snowmen and \(cat) stay in front of app windows. Click to grab an object or pet \(cat)."
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ChoiceRow(label: "Window Layer", choices: ObjectLayer.allCases, title: \.title, selection: Binding(
                get: { layer }, set: { if $0 != layer { send(.setObjectLayer($0)) } }
            ))
            .accessibilityHint("Sets when the tree, snowballs, snowmen and \(cat) appear in front of windows on every screen.")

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
        VStack(alignment: .leading, spacing: 8) {
            ChoiceRow(label: "Snowman", choices: SnowmanStyle.allCases, title: \.title, selection: Binding(
                get: { style }, set: { if $0 != style { send(.setSnowmanStyle($0)) } }
            ))
            .accessibilityHint(hint)
            .help(hint)

            Note(
                hasSnowballControls
                    ? "Stack up to three snowballs. This style applies to all snowmen."
                    : "Choose Make a Snowball in the menu bar. Roll it through snow to grow it, and drop one snowball onto another to stack up to three. Lift the top ball to take them apart. This style applies to all snowmen."
            )
        }
    }
}
