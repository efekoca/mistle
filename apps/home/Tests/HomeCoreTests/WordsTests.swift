import SwiftUI
import XCTest

@testable import HomeCore

final class WordsTests: XCTestCase {
    func testFillReordersAndRepeatsWithoutReinterpretingValues() {
        XCTAssertEqual(Words.fill("{1} of {0}, {1}", ["a{0}", 2]), "2 of a{0}, 2")
        XCTAssertEqual(Words.fill("No places", []), "No places")
    }

    func testNameEndings() {
        for (name, possessive, object) in [
            ("Kiri", "Kiri’nin", "Kiri’yi"),
            ("Pamuk", "Pamuk’un", "Pamuk’u"),
            ("Luna", "Luna’nın", "Luna’yı"),
            ("Gümüş", "Gümüş’ün", "Gümüş’ü"),
            ("Zeytin", "Zeytin’in", "Zeytin’i"),
        ] {
            XCTAssertEqual(Words.fill("{0:nin}", [name]), possessive)
            XCTAssertEqual(Words.fill("{0:yi}", [name]), object)
        }
    }

    @MainActor
    func testTranslatedBreakKeepsTheTimeEmphasized() throws {
        try Language.$current.withValue(Language.Voice { _ in "{0} first" }) {
            var state = PictureTests.state
            state.language = .turkish
            state.breakMaxMinutes = 60
            _ = Agent(showing: state)
            let controls = try XCTUnwrap(BreakControls(state))
            let status = controls.styledStatus(endingAt: "14:30")
            XCTAssertEqual(String(status.characters), "14:30 first")
            XCTAssertEqual(status.runs.first?.inlinePresentationIntent, .stronglyEmphasized)
            XCTAssertNil(status.runs.last?.inlinePresentationIntent)
        }
        XCTAssertEqual(Language.spoken, .english)
    }

    func testVisibleLiteralsUseTranslation() throws {
        let home = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../Sources/HomeCore").standardized
        let files = try FileManager.default.contentsOfDirectory(at: home, includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "swift" }
        XCTAssertFalse(files.isEmpty)
        let labels = #"\b(?:Text|TextField|Heading|Note|Toggle|Button|Label|Picker|ProgressView|ContentUnavailableView|recipeRow|help|alert|confirmationDialog|accessibilityLabel|accessibilityValue|accessibilityHint|accessibilityAnnouncement)\s*\("#
        let arguments = #"\b(?:title|text|label|verbatim|named|prompt):"#
        let assignments = #"\b(?:nameFieldStringValue|feedback|message|title|label|note|hint|status|reason|detail|text)\s*="#
        let cases = #"\bcase \.\w+:\s*(?="[A-Z])"#
        let visible = [labels, arguments, assignments, cases].joined(separator: "|")
        let literal = try Regex(#"(?:"# + visible + #")\s*(?:[^"\n()]*\?\s*)?"([^"\n]*)""#)
        let names = ["Mistle", "MIST-XXXX-XXXX-XXXX-XXXX", "English", "Türkçe"]
        for file in files {
            let source = try String(contentsOf: file, encoding: .utf8)
            for match in source.matches(of: literal) {
                let word = String(match.output[1].substring!)
                if names.contains(word) { continue }
                let line = source[..<match.range.lowerBound].filter { $0 == "\n" }.count + 1
                XCTFail("\(file.lastPathComponent):\(line) needs tr for \(word)")
            }
            XCTAssertFalse(source.contains("rawValue.capitalized"), file.lastPathComponent)
        }
    }
}
