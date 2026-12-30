import SwiftUI

struct BreakControls {
    let limit: Int
    let deadline: Date?
    let pausedManually: Bool

    init?(_ state: AgentState) {
        guard let limit = state.breakMaxMinutes, limit > 0 else { return nil }
        self.limit = limit
        deadline = state.breakUntilMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
        pausedManually = state.pausedManually == true
    }

    var presets: [Int] { [10, 30, 60].filter { $0 <= limit } }

    func start(_ text: String) -> Command? {
        let digits = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard deadline == nil, digits.allSatisfy({ $0.isNumber }),
              let minutes = Int(digits), (1...limit).contains(minutes) else { return nil }
        return .startBreak(minutes: minutes)
    }

    func status(endingAt time: String) -> String {
        pausedManually ? tr("Break ends at {0}", time) : tr("Effects resume at {0}", time)
    }

    func status(in timeZone: TimeZone) -> String? {
        endTime(in: timeZone).map(status(endingAt:))
    }

    func styledStatus(endingAt time: String) -> AttributedString {
        var text = AttributedString(status(endingAt: time))
        if let range = text.range(of: time) {
            text[range].foregroundColor = .resumeTime
            text[range].inlinePresentationIntent = .stronglyEmphasized
        }
        return text
    }

    func endTime(in timeZone: TimeZone) -> String? {
        guard let deadline else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        return String(format: "%02d:%02d", locale: Language.spoken.locale, calendar.component(.hour, from: deadline),
                      calendar.component(.minute, from: deadline))
    }
}

struct BreakRow: View {
    let controls: BreakControls
    let send: (Command) -> Void
    @Environment(\.timeZone) private var timeZone
    @State private var custom = false
    @State private var input = ""

    var body: some View {
        if let time = controls.endTime(in: timeZone) {
            AdaptiveRow {
                Text(controls.styledStatus(endingAt: time))
                    .monospacedDigit()
                    .homeFont(12, .medium)
            } actions: {
                Button { send(.endBreak) } label: {
                    HStack(spacing: 8) {
                        HomeIcon("timer", 16)
                        Text(label: tr("End Break"))
                    }
                }
                .buttonStyle(HomeButton(primary: true))
                .accessibilityHint(controls.pausedManually ? tr("Effects will stay paused.") : tr("Resumes effects now."))
            }
        } else {
            AdaptiveRow {
                Text(label: tr("Take a Break")).homeFont(12, .medium)
            } actions: {
                choices
            }
            .popover(isPresented: $custom) {
                VStack(alignment: .leading, spacing: 10) {
                    Text(label: tr("Take a Break")).font(.headline)
                    Text(label: tr("Enter 1 to {0} minutes.", controls.limit)).foregroundStyle(Color.soft)
                    HStack {
                        TextField(tr("Minutes"), text: $input)
                            .textFieldStyle(.roundedBorder)
                            .frame(minWidth: 88)
                            .onSubmit(start)
                        Button(label: tr("Start Break"), action: start)
                            .disabled(controls.start(input) == nil)
                    }
                }
                .padding().homeStyle()
            }
            .onDisappear { custom = false }
        }
    }

    private var choices: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { buttons }.fixedSize()
            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                buttons
            }
        }
    }

    @ViewBuilder private var buttons: some View {
        ForEach(controls.presets, id: \.self) { minutes in
            Button(label: minutes == 60 ? tr("1 hour") : tr("{0} min", minutes)) {
                send(.startBreak(minutes: minutes))
            }
            .accessibilityLabel(tr("Take a break for {0} minutes", minutes))
        }
        Button(label: tr("Custom…")) {
            input = ""
            custom = true
        }
        .accessibilityLabel(tr("Choose a custom break duration"))
    }

    private func start() {
        guard let command = controls.start(input) else { return }
        custom = false
        send(command)
    }
}
