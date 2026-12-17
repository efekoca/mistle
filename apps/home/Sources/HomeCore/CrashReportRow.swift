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
                Text("Mistle quit unexpectedly on \(date.formatted(date: .abbreviated, time: .omitted)).")
                    .fixedSize(horizontal: false, vertical: true)
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 4) { actions(file, reportMs) }
                    VStack(alignment: .leading, spacing: 8) { actions(file, reportMs) }
                }
                if let feedback { Note(feedback) }
            }
            .onChange(of: reportMs) { feedback = nil }
        }
    }

    @ViewBuilder
    private func actions(_ file: URL, _ ms: UInt64) -> some View {
        Button("Show Report") {
            guard FileManager.default.fileExists(atPath: file.path) else {
                feedback = "The report is no longer available."
                return
            }
            NSWorkspace.shared.activateFileViewerSelecting([file])
        }
        .accessibilityHint("Reveals the local report in Finder.")
        Button("Copy Report") {
            guard let attributes = try? file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey]),
                  attributes.isRegularFile == true, attributes.isSymbolicLink == false,
                  let text = try? String(contentsOf: file, encoding: .utf8) else {
                feedback = "The report is no longer available."
                return
            }
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            feedback = pasteboard.setString(text, forType: .string) ? "Report copied." : "Couldn’t copy the report."
        }
        .accessibilityHint("Copies the plain text to the clipboard.")
        Button("Dismiss") { send(.dismissCrashReport(reportMs: ms)) }
            .accessibilityHint("Marks the report as reviewed and keeps the file.")
    }
}
