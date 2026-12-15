import SwiftUI

enum SettingsTab: String, CaseIterable {
    case snow = "Snow"
    case objects = "Objects"
    case wallpaper = "Wallpaper"
    case general = "General"

    static func available(in state: AgentState) -> [Self] {
        allCases.filter {
            $0 != .objects || state.objectLayer != nil || state.snowmanStyle != nil || state.tree != nil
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
            SnowSection(state: state, send: send)
            ScreensSection(state: state, send: send)
            WindowsSection(state: state, send: send)
            DockSection(state: state, send: send)
        case .objects:
            if let warning = state.objectsError {
                Section {
                    Label(warning, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let memory = state.memory {
                MemorySection(memory: memory, send: send)
            }
            if let layer = state.objectLayer {
                ObjectLayerSection(layer: layer, send: send)
            }
            if let style = state.snowmanStyle {
                SnowmanSection(style: style, send: send)
            }
            if let removal = SnowballRemoval(state) {
                RemoveSnowballsSection(removal: removal, send: send)
            }
            if let tree = state.tree {
                TreeSection(tree: tree, treeSize: state.treeSize, paused: state.paused, send: send)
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

struct SnowballRemoval {
    let empty: Bool
    let offerAll: Bool

    init?(_ state: AgentState) {
        // v3 added windResting and removeSnowballs together. Counts can still be missing.
        guard state.snowballs != nil || state.windResting != nil else { return nil }
        empty = state.snowballs == Snowballs(loose: 0, snowmen: 0)
        let multiple = state.snowballs.map { $0.loose > 1 || $0.snowmen > 1 || ($0.loose > 0 && $0.snowmen > 0) }
        offerAll = state.screens.count > 1 && (multiple ?? true)
    }

    var message: String {
        let target = "“This Screen” means the screen under your pointer when Mistle receives the request."
        let scope = offerAll ? " “All Screens” includes disconnected screens." : ""
        return "\(target)\(scope) Your trees stay in place."
    }
}

private struct RemoveSnowballsSection: View {
    let removal: SnowballRemoval
    let send: (Command) -> Void
    @State private var confirming = false

    var body: some View {
        Section {
            Button("Remove Snowballs…", role: .destructive) { confirming = true }
                .disabled(removal.empty)
                .confirmationDialog(
                    "Remove snowballs and snowmen?", isPresented: $confirming, titleVisibility: .visible
                ) {
                    Button("Remove from This Screen", role: .destructive) { send(.removeSnowballs(all: false)) }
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
            Note("Choose Make a Snowball in the menu bar. Roll it through snow to grow it, and drop one snowball onto another to stack up to three. Lift the top ball to take them apart. This style applies to all snowmen.")
        }
    }
}
