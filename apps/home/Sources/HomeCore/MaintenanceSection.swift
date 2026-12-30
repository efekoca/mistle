import SwiftUI

enum ResetChoice: String, CaseIterable {
    case cancel = "Cancel"
    case reset = "Reset Effects"

    var title: String { self == .cancel ? tr("Cancel") : tr("Reset Effects") }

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
                Heading(tr("Reset and Removal"))
                AdaptiveRow {
                    Note(tr("Restore the default look of your effects."))
                } actions: {
                    Button(label: tr("Reset Effects…")) { confirming = true }
                        .accessibilityHint(tr("Review what will change before resetting."))
                }
                AdaptiveRow {
                    Note(tr("Before you delete Mistle."))
                } actions: {
                    Button(label: tr("Prepare to Remove Mistle…")) { agent?.removal = RemovalFlow() }
                        .accessibilityHint(tr("Opens a step-by-step guide. You choose when to quit."))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 12).topRule()
            }
            .alert(tr("Reset Effects?"), isPresented: $confirming) {
                ForEach(ResetChoice.allCases, id: \.self) { choice in
                    Button(choice.title, role: choice == .cancel ? .cancel : .destructive) {
                        if let command = choice.command { send(command) }
                    }
                    .keyboardShortcut(choice == .defaultChoice ? .defaultAction : nil)
                }
            } message: {
                Text(label: tr("The Snowfall and Automatic switches, snow density, wind, snowflake style, crystal size, frame rate, reading comfort, window layer, and the motion level and details of the wallpaper go back to their defaults.")
                     + "\n\n" + tr("Your tree, snowballs, snowmen, memories, cat, wallpaper and all other settings stay as they are."))
            }
        }
    }
}
