import SwiftUI

enum ResetChoice: String, CaseIterable {
    case cancel = "Cancel"
    case reset = "Reset Effects"

    static let defaultChoice = Self.cancel
    var command: Command? { self == .reset ? .resetEffects : nil }
}

struct MaintenanceSection: View {
    let state: AgentState
    let send: (Command) -> Void
    @Environment(Agent.self) private var agent: Agent?
    @State private var confirming = false

    var body: some View {
        if state.wallpaperRestoreKeys != nil {
            Card(spacing: 12) {
                Heading("Reset and Removal")
                AdaptiveRow {
                    Note("Restore the default look of your effects.")
                } actions: {
                    Button("Reset Effects…") { confirming = true }
                        .fixedSize()
                        .accessibilityHint("Review what will change before resetting.")
                }
                AdaptiveRow {
                    Note("Before you delete Mistle.")
                } actions: {
                    Button("Prepare to Remove Mistle…") { agent?.removal = RemovalFlow() }
                        .fixedSize()
                        .accessibilityHint("Opens a step-by-step guide. You choose when to quit.")
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 12).topRule()
            }
            .alert("Reset Effects?", isPresented: $confirming) {
                ForEach(ResetChoice.allCases, id: \.self) { choice in
                    Button(choice.rawValue, role: choice == .cancel ? .cancel : .destructive) {
                        if let command = choice.command { send(command) }
                    }
                    .keyboardShortcut(choice == .defaultChoice ? .defaultAction : nil)
                }
            } message: {
                Text("""
                Reset snow density, wind, flake mode and size, frame rate, object layer, and wallpaper motion level and details.

                Keep your tree, snowballs, snowmen and memories. Screen choices, wallpaper and scene, the motion switch, Launch at Login, Dock Support, Keep Windows Clean, Hesper and snowplow automation, breaks and pause stay as they are.
                """)
            }
        }
    }
}
