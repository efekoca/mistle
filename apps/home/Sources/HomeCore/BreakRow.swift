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

    var statusLabel: String { pausedManually ? "Break ends at" : "Effects resume at" }

    func status(in timeZone: TimeZone) -> String? {
        endTime(in: timeZone).map { "\(statusLabel) \($0)" }
    }

    func endTime(in timeZone: TimeZone) -> String? {
        guard let deadline else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        return String(format: "%02d:%02d", calendar.component(.hour, from: deadline),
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
                Text("\(controls.statusLabel) \(Text(time).foregroundStyle(Color.resumeTime).bold())")
                    .monospacedDigit()
                    .homeFont(12, .medium)
            } actions: {
                Button { send(.endBreak) } label: {
                    HStack(spacing: 8) {
                        HomeIcon("timer", 16)
                        Text("End Break")
                    }
                }
                .buttonStyle(HomeButton(primary: true))
                .accessibilityHint(controls.pausedManually ? "Effects will stay paused." : "Resumes effects now.")
            }
        } else {
            AdaptiveRow {
                Text("Take a Break").homeFont(12, .medium)
            } actions: {
                choices
            }
            .popover(isPresented: $custom) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Take a Break").font(.headline)
                    Text("Enter 1 to \(String(controls.limit)) minutes.").foregroundStyle(Color.soft)
                    HStack {
                        TextField("Minutes", text: $input)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 88)
                            .onSubmit(start)
                        Button("Start Break", action: start)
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
            Button(minutes == 60 ? "1 hour" : "\(minutes) min") {
                send(.startBreak(minutes: minutes))
            }
            .accessibilityLabel("Take a break for \(minutes) minutes")
        }
        Button("Custom…") {
            input = ""
            custom = true
        }
        .accessibilityLabel("Choose a custom break duration")
    }

    private func start() {
        guard let command = controls.start(input) else { return }
        custom = false
        send(command)
    }
}
