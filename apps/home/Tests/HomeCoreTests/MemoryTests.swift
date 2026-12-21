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
            Memory(style: .topHat, balls: 3, wind: "Blizzard", density: "Very heavy", light: .day, kept: true),
        ]
        XCTAssertEqual(cards[0].sentence, "Two snowballs met in the evening breeze.")
        XCTAssertEqual(cards[1].sentence, "Two snowballs met in the still night air.")
        XCTAssertTrue(cards[3].sentence.hasPrefix("Three snowballs met"))
        for card in cards {
            state.memory = card
            XCTAssertTrue(SettingsTab.available(in: state).contains(.objects))
            let view = VStack(spacing: 12) {
                MemorySection(memory: card) { _ in XCTFail("Drawing sent a command") }
            }
            .padding(16).frame(width: card.style == .topHat ? 520 : 340).homeStyle()
            try draw(view, "memory_\(card.style.rawValue)\(card.balls == 3 ? "_three" : "")",
                     scheme: card.kept ? .dark : .light)
        }
    }
}
