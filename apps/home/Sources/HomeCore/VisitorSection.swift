import SwiftUI

struct VisitorControls {
    let status: String?
    let automatic: Bool?
    let canEnd: Bool
    static let footnote = "Hesper may stop by while you’re idle and slips away as soon as you’re back."

    init?(_ state: AgentState) {
        guard let running = state.hesperRunning, let available = state.hesperAvailable else { return nil }
        automatic = state.hesperAuto
        canEnd = running && automatic != nil
        if state.paused {
            status = "Resume effects to invite Hesper."
        } else if state.snowplowRunning == true {
            status = "Wait for the snowplow to finish."
        } else if !available {
            status = DisplayAvailability.unavailableReason(in: state)
        } else {
            status = running ? "Hesper is visiting…" : nil
        }
    }

    var hint: String {
        status == nil ? "Hesper walks through the snow on one screen and raises a lantern." : ""
    }
}

struct VisitorSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let controls = VisitorControls(state) {
            Section {
                HStack {
                    Button("Invite Hesper") { send(.inviteHesper) }
                        .disabled(controls.status != nil)
                        .accessibilityHint(controls.hint)
                    if controls.canEnd {
                        Button("End Visit") { send(.endHesperVisit) }
                            .accessibilityLabel("End Hesper’s Visit")
                            .accessibilityHint("Leaves the snow and footprints in place.")
                    }
                    if let status = controls.status {
                        Note(status)
                    } else {
                        Note(controls.hint).accessibilityHidden(true)
                    }
                }
                if let automatic = controls.automatic {
                    Toggle("Surprise Visits", isOn: Binding(
                        get: { automatic }, set: { send(.setHesperAuto($0)) }))
                        .accessibilityLabel("Surprise Visits from Hesper")
                        .accessibilityHint(VisitorControls.footnote)
                }
            } header: {
                Text("Visitor")
            } footer: {
                if controls.automatic != nil {
                    Note(VisitorControls.footnote).accessibilityHidden(true)
                }
            }
        }
    }
}
