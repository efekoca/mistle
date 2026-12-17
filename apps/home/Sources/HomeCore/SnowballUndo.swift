import SwiftUI

private extension Snowballs {
    var description: String {
        let balls = loose == 1 ? "1 snowball" : "\(loose) snowballs"
        let stacks = snowmen == 1 ? "1 snowman" : "\(snowmen) snowmen"
        if snowmen == 0 { return balls }
        if loose == 0 { return stacks }
        return "\(balls) and \(stacks)"
    }
}

struct SnowballUndo {
    let canRestore: Bool
    let message: String

    init?(_ state: AgentState) {
        guard let total = state.undoSnowballs, total.loose + total.snowmen > 0 else { return nil }
        var ready = Snowballs(loose: 0, snowmen: 0)
        for screen in state.screens where screen.on {
            guard let counts = screen.undoSnowballs else { continue }
            ready.loose += counts.loose
            ready.snowmen += counts.snowmen
        }
        canRestore = ready.loose + ready.snowmen > 0
        if !canRestore {
            message = "Reconnect or turn on a display to restore \(total.description)."
        } else if ready == total {
            message = "Restore \(ready.description)."
        } else {
            message = "Restore \(ready.description) now. Reconnect or turn on other displays for the rest."
        }
    }
}

struct SnowballUndoRow: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let restored = state.restoredSnowballs {
            Note("Restored \(restored.description).")
        }
        if let undo = SnowballUndo(state) {
            HStack(spacing: 8) {
                Note(undo.message)
                Spacer(minLength: 0)
                Button("Undo") { send(.undoRemoveSnowballs) }
                    .accessibilityLabel("Undo Remove Snowballs")
                    .accessibilityHint(undo.message)
                    .disabled(!undo.canRestore)
            }
        }
    }
}
