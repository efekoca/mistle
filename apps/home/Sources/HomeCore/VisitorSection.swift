import SwiftUI

struct VisitorControls {
    let status: String?

    init?(_ state: AgentState) {
        guard let running = state.hesperRunning, let available = state.hesperAvailable else { return nil }
        if state.paused {
            status = "Resume snowfall to invite Hesper."
        } else if state.snowplowRunning == true {
            status = "Wait for the snowplow to finish."
        } else if !available {
            status = "Waiting for snow on an active display."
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
            Section("Visitor") {
                HStack {
                    Button("Invite Hesper") { send(.inviteHesper) }
                        .disabled(controls.status != nil)
                        .accessibilityHint(controls.hint)
                    if let status = controls.status {
                        Note(status)
                    } else {
                        Note(controls.hint).accessibilityHidden(true)
                    }
                }
            }
        }
    }
}
