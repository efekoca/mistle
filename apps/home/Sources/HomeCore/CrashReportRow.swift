import AppKit
import SwiftUI

struct CrashReportRow: View {
    let reportMs: UInt64?
    let send: (Command) -> Void
    @State private var feedback: String?

    var body: some View {
        if let reportMs {
            let date = Date(timeIntervalSince1970: Double(reportMs) / 1000)
            let file = URL(fileURLWithPath: Agent.socketPath).deletingLastPathComponent()
                .appendingPathComponent("Crashes/mistle-\(reportMs).txt")
            Card {
                let style = Date.FormatStyle(date: .abbreviated, time: .omitted).locale(Language.spoken.locale)
                Text(label: tr("Mistle quit unexpectedly on {0}.", date.formatted(style)))
                    .fixedSize(horizontal: false, vertical: true)
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 4) { actions(file, reportMs) }
                    VStack(alignment: .leading, spacing: 8) { actions(file, reportMs) }
                }
                if let feedback { Note(feedback) }
            }
            .onChange(of: reportMs) { feedback = nil }
            .onChange(of: Language.spoken) { feedback = nil }
        }
    }

    @ViewBuilder
    private func actions(_ file: URL, _ ms: UInt64) -> some View {
        Button(label: tr("Show Report")) {
            guard FileManager.default.fileExists(atPath: file.path) else {
                feedback = tr("The report is no longer available.")
                return
            }
            NSWorkspace.shared.activateFileViewerSelecting([file])
        }
        .accessibilityHint(tr("Reveals the local report in Finder."))
        Button(label: tr("Copy Report")) {
            guard let attributes = try? file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey]),
                  attributes.isRegularFile == true, attributes.isSymbolicLink == false,
                  let text = try? String(contentsOf: file, encoding: .utf8) else {
                feedback = tr("The report is no longer available.")
                return
            }
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            feedback = pasteboard.setString(text, forType: .string) ? tr("Report copied.") : tr("Couldn’t copy the report.")
        }
        .accessibilityHint(tr("Copies the plain text to the clipboard."))
        Button(label: tr("Dismiss")) { send(.dismissCrashReport(reportMs: ms)) }
            .accessibilityHint(tr("Marks the report as reviewed and keeps the file."))
    }
}
