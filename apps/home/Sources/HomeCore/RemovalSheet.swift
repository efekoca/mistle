import SwiftUI

struct RemovalSheet: View {
    let flow: RemovalFlow
    let agent: Agent
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Heading("Prepare to Remove Mistle")
            Note("Mistle restores saved images only where its wallpaper is still showing. Pictures you chose later stay in place. Cropping and placement may change.")
            ScrollView { steps.padding(2) }
                .frame(maxHeight: 360)
                .fixedSize(horizontal: false, vertical: true)
            if flow.current == .quit {
                if flow.complete {
                    Text("After quitting, drag Mistle to the Trash in Finder.")
                } else {
                    Text("Some steps are unfinished. Review them before quitting and dragging Mistle to the Trash.")
                        .foregroundStyle(Color.removal)
                }
                if case .failed(let message) = flow.results[.quit] { failure(message) }
            }
            if agent.state == nil {
                Note("Waiting for Mistle to reconnect…")
            } else if agent.state?.wallpaperChanging == true {
                Note("Waiting for macOS to confirm the wallpaper change…")
            }
            actions
        }
        .padding(20)
        .frame(width: 440)
        .homeStyle()
        .interactiveDismissDisabled(flow.busy)
        .task(id: flow.attempt) {
            guard flow.busy else { return }
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            flow.fail("Mistle didn’t confirm this step. Check the result and try again.")
        }
    }

    private var steps: some View {
        Card(spacing: 12) {
            ForEach(RemovalFlow.Step.allCases.dropLast(), id: \.self) { step in
                VStack(alignment: .leading, spacing: 4) {
                    Text("\(step.rawValue + 1). \(step.title)").fontWeight(.medium)
                    switch flow.results[step] {
                    case nil: Note(flow.current == step ? "Ready" : "Waiting")
                    case .working: Note("Working…")
                    case .confirming: Note("Checking each desktop…")
                    case .pending:
                        Note("Still pending. If you chose a new picture, you can continue. Otherwise, return to the desktop showing Mistle and retry.")
                    case .done(let message): Note(message)
                    case .failed(let message): failure(message)
                    }
                    if step == .wallpaper, flow.results[step] != nil, !flow.busy || flow.current != step {
                        ForEach(flow.pending.indices, id: \.self) { i in
                            Note(flow.pending[i])
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, step == .login ? 0 : 12)
                .topRule(step != .login)
                .accessibilityElement(children: .combine)
            }
        }
    }

    private func failure(_ message: String) -> some View {
        Text(message).homeFont(12).foregroundStyle(Color.removal)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var actions: some View {
        HStack {
            Button("Close") { dismiss() }
                .keyboardShortcut(.cancelAction)
                .disabled(flow.busy)
                .accessibilityHint("Closes the guide. Completed changes stay in place.")
            Spacer()
            if flow.canContinue {
                Button("Continue") { flow.skip() }
                    .accessibilityHint("Leaves this step unfinished and moves to the next one.")
            }
            Button(flow.busy ? "Working…" : flow.results[flow.current] == nil ? flow.current.title : "Retry") {
                if let command = flow.start() { agent.send(command) }
            }
            .buttonStyle(HomeButton(primary: true))
            .disabled(flow.busy || agent.state?.wallpaperRestoreKeys == nil || agent.state?.wallpaperChanging == true)
            .accessibilityHint(flow.current.title)
        }
    }
}
