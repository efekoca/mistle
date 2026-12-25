import AppKit
import SwiftUI
import XCTest

@testable import HomeCore

/// Types in the cat's name field, in a window that never comes on screen.
@MainActor
final class CatNameTests: XCTestCase {
    @MainActor @Observable
    final class Desktop {
        var state = PictureTests.state
        var sent: [Command] = []

        func answer() {
            guard case .setCatName(let name) = sent.last else { return }
            state.catName = name.isEmpty ? state.catDefaultName : name
        }
    }

    private struct Card: View {
        let desktop: Desktop
        var body: some View { CatSection(state: desktop.state) { desktop.sent.append($0) } }
    }

    private func field(in view: NSView) -> NSTextField? {
        if let field = view as? NSTextField, field.isEditable { return field }
        return view.subviews.lazy.compactMap { self.field(in: $0) }.first
    }

    func testTypedNameOutlivesReturnAndLeavingTheField() throws {
        _ = NSApplication.shared
        let desktop = Desktop()
        (desktop.state.catEnabled, desktop.state.catCoat) = (true, .ginger)
        try PictureTests.addCatName(to: &desktop.state)
        let host = NSHostingView(rootView: Card(desktop: desktop))
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 520, height: 400), styleMask: .titled,
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        let field = try XCTUnwrap(field(in: host))
        func pass() { RunLoop.main.run(until: Date().addingTimeInterval(0.1)) }

        for (name, enter) in [("Pamuk", true), ("Pati", false), ("Mırmır", true), ("", true), ("Duman", false)] {
            desktop.sent = []
            window.makeFirstResponder(field)
            pass()
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            editor.selectAll(nil)
            editor.insertText(name, replacementRange: editor.selectedRange())
            if enter { editor.insertNewline(nil) } else { window.makeFirstResponder(nil) }
            pass()
            XCTAssertEqual(field.stringValue, name, "before the agent answers")
            desktop.answer()
            pass()
            window.makeFirstResponder(nil)
            pass()
            XCTAssertEqual(field.stringValue, name)
            XCTAssertEqual(desktop.sent, [.setCatName(name)])
        }
    }
}
