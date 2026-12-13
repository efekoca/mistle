import SwiftUI

enum SettingsTab: String, CaseIterable {
    case snow = "Snow"
    case objects = "Objects"
    case wallpaper = "Wallpaper"
    case general = "General"

    static func available(in state: AgentState) -> [Self] {
        allCases.filter {
            $0 != .objects || state.tree != nil || SnowplowControls(state) != nil || VisitorControls(state) != nil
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
    let send: (Command) -> Void
    let openTour: () -> Void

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
            Form {
                sections(for: current)
            }
            .formStyle(.grouped)
            .id(current)
        }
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
            if let tree = state.tree {
                TreeSection(tree: tree, treeSize: state.treeSize, paused: state.paused, send: send)
            }
            VisitorSection(state: state, send: send)
            SnowplowSection(state: state, send: send)
        case .wallpaper:
            WallpaperSection(state: state, send: send)
        case .general:
            GeneralSection(state: state, send: send)
            Section {
                Button("Take the Tour Again", action: openTour)
            }
        }
    }
}
