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
            Card(spacing: 4) {
                ActivityHeader(title: "Visitor", icon: "tile-hesper", note: controls.status ?? controls.hint,
                               hideNote: controls.status == nil) {
                    Button("Invite Hesper") { send(.inviteHesper) }
                        .disabled(controls.status != nil)
                        .accessibilityHint(controls.hint)
                    if controls.canEnd {
                        Button("End Visit") { send(.endHesperVisit) }
                            .buttonStyle(HomeButton(primary: true))
                            .accessibilityLabel("End Hesper’s Visit")
                            .accessibilityHint("Leaves the snow and footprints in place.")
                    }
                }
                if let automatic = controls.automatic {
                    Toggle("Surprise Visits", isOn: Binding(
                        get: { automatic }, set: { send(.setHesperAuto($0)) }))
                        .accessibilityLabel("Surprise Visits from Hesper")
                        .accessibilityHint(VisitorControls.footnote)
                        .padding(.top, 12).topRule().padding(.top, 8)
                    Note(VisitorControls.footnote).accessibilityHidden(true)
                }
            }
        }
    }
}

struct ActivityHeader<Actions: View>: View {
    let title: String
    let icon: String
    let note: String?
    var hideNote = false
    var muted = false
    @ViewBuilder var actions: Actions

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                details.frame(minWidth: 180, idealWidth: 180, maxWidth: .infinity, alignment: .leading)
                buttons.fixedSize()
            }
            VStack(alignment: .leading, spacing: 8) {
                details
                buttons
            }
        }
        .frame(minHeight: 52)
    }

    private var details: some View {
        HStack(spacing: 12) {
            HomeIcon(icon, 72, 48, template: false)
                .opacity(muted ? 0.5 : 1).saturation(muted ? 0.55 : 1)
            VStack(alignment: .leading, spacing: 4) {
                Heading(title)
                if let note { Note(note).accessibilityHidden(hideNote) }
            }
        }
    }

    private var buttons: some View {
        HStack(spacing: 8) { actions }.frame(minWidth: 112, alignment: .trailing)
    }
}
