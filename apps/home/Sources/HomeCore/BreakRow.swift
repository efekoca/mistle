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

    func status(in timeZone: TimeZone) -> String? {
        guard let deadline else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let time = String(format: "%02d:%02d", calendar.component(.hour, from: deadline),
                          calendar.component(.minute, from: deadline))
        return pausedManually ? "Break ends at \(time)" : "Resumes at \(time)"
    }
}

struct BreakRow: View {
    let controls: BreakControls
    let send: (Command) -> Void
    @Environment(\.timeZone) private var timeZone
    @State private var custom = false
    @State private var input = ""

    var body: some View {
        if let status = controls.status(in: timeZone) {
            HStack {
                Text(status).monospacedDigit()
                Spacer()
                Button("End Break") { send(.endBreak) }
                    .accessibilityHint(controls.pausedManually ? "Effects will stay paused." : "Resumes effects now.")
            }
        } else {
            ViewThatFits(in: .horizontal) {
                HStack {
                    Text("Take a Break")
                    Spacer(minLength: 8)
                    choices
                }
                VStack(alignment: .leading, spacing: 6) {
                    Text("Take a Break")
                    choices
                }
            }
            .popover(isPresented: $custom) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Take a Break").font(.headline)
                    Text("Enter 1 to \(String(controls.limit)) minutes.").foregroundStyle(.secondary)
                    HStack {
                        TextField("Minutes", text: $input)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 88)
                            .onSubmit(start)
                        Button("Start Break", action: start)
                            .disabled(controls.start(input) == nil)
                    }
                }
                .padding()
            }
            .onDisappear { custom = false }
        }
    }

    private var choices: some View {
        HStack(spacing: 6) {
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
        .controlSize(.small)
        .fixedSize()
    }

    private func start() {
        guard let command = controls.start(input) else { return }
        custom = false
        send(command)
    }
}
