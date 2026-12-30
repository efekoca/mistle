import SwiftUI

private extension Snowballs {
    var description: String {
        let balls = loose == 1 ? tr("1 snowball") : tr("{0} snowballs", loose)
        let stacks = snowmen == 1 ? tr("1 snowman") : tr("{0} snowmen", snowmen)
        if snowmen == 0 { return balls }
        if loose == 0 { return stacks }
        return tr("{0} and {1}", balls, stacks)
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
            message = tr("Reconnect or turn on a display to restore {0}.", total.description)
        } else if ready == total {
            message = tr("Restore {0}.", ready.description)
        } else {
            message = tr("Restore {0} now. Reconnect or turn on other displays for the rest.", ready.description)
        }
    }
}

struct SnowballUndoRow: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let restored = state.restoredSnowballs {
            Note(tr("Restored {0}.", restored.description))
        }
        if let undo = SnowballUndo(state) {
            HStack(spacing: 8) {
                Note(undo.message)
                Spacer(minLength: 0)
                Button(label: tr("Undo")) { send(.undoRemoveSnowballs) }
                    .accessibilityLabel(tr("Undo Remove Snowballs"))
                    .accessibilityHint(undo.message)
                    .disabled(!undo.canRestore)
            }
        }
    }
}
