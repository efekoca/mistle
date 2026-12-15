import SwiftUI
import XCTest
@testable import HomeCore

extension PictureTests {
    func testMemoryPrints() throws {
        var state = Self.state
        let cards = [
            Memory(style: .topHat, balls: 2, wind: "Breeze", density: "Heavy", light: .evening, kept: false),
            Memory(style: .beanie, balls: 2, wind: "Calm", density: "Light", light: .night, kept: true),
            Memory(style: .plain, balls: 2, wind: "Windy", density: "Moderate", light: .morning, kept: false),
        ]
        XCTAssertEqual(cards[0].sentence, "Two snowballs met in the evening breeze.")
        XCTAssertEqual(cards[1].sentence, "Two snowballs met in the still night air.")
        for card in cards {
            state.memory = card
            XCTAssertTrue(SettingsTab.available(in: state).contains(.objects))
            let view = Form {
                MemorySection(memory: card) { _ in XCTFail("Drawing sent a command") }
            }
            .formStyle(.grouped)
            .frame(width: card.style == .topHat ? 460 : 340, height: 190)
            try draw(view, "memory_\(card.style.rawValue)", scheme: card.kept ? .dark : .light)
        }
    }
}
