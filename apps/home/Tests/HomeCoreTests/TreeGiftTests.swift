import XCTest

@testable import HomeCore

final class TreeGiftTests: XCTestCase {
    func testGiftEditsKeepSelectionAndRoundTripThroughTheAgentCommand() throws {
        var edit = GiftEdit(layout: TreeGifts())
        let classic = edit.layout
        edit.layout.enabled = false
        XCTAssertEqual(edit.layout.items, classic.items)
        edit.add()
        XCTAssertTrue(edit.layout.enabled)
        XCTAssertEqual(edit.current, .init(style: .sapphire, x: 92))
        edit.add()
        edit.add()
        edit.add()
        XCTAssertEqual(edit.layout.items.map(\.x), [16, 34, 112, 92, 64, 48])
        XCTAssertEqual(edit.selected, 5)
        edit.move(to: 82.71)
        XCTAssertEqual(edit.current?.x, 82.5)
        edit.reorder(-1)
        XCTAssertEqual(edit.selected, 4)
        XCTAssertEqual(edit.current?.x, 82.5)
        edit.reorder(1)
        edit.remove()
        XCTAssertEqual(edit.current?.x, 64)
        edit.move(to: -999)
        XCTAssertEqual(edit.current?.x, -12)
        XCTAssertEqual(edit.current?.percent, 0)
        edit.move(to: 999)
        XCTAssertEqual(edit.current?.x, 142)
        XCTAssertEqual(edit.current?.percent, 100)
        let command = Command.setTreeGifts(edit.layout)
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Wire.line(command)), command)
        edit.remove()
        edit.remove()
        XCTAssertEqual(edit.layout, classic)
        for _ in 0...3 { edit.remove() }
        XCTAssertNil(edit.current)
        edit.add()
        XCTAssertEqual(edit.selected, 0)
        XCTAssertEqual(edit.current, .init(style: .ruby, x: 16))
    }

    func testGiftAtlasAndHorizontalLimits() throws {
        for style in TreeGifts.Style.allCases {
            let image = try XCTUnwrap(TreeArtwork.gift(style))
            XCTAssertEqual(image.width, Int(style.tile.width) * 3)
            XCTAssertEqual(image.height, Int(style.tile.height) * 3)
            for x in [TreeGifts.range.lowerBound, TreeGifts.range.upperBound] {
                let box = TreeGifts.Gift(style: style, x: x)
                XCTAssertEqual(box.frame.midX, x)
                XCTAssertEqual(box.frame.maxY, 200)
                var gifts = TreeGifts()
                gifts.items = [box]
                XCTAssertLessThanOrEqual(gifts.width, 194)
                XCTAssertLessThanOrEqual(box.frame.maxX, 65 + gifts.width / 2)
                XCTAssertGreaterThanOrEqual(box.frame.minX, 65 - gifts.width / 2)
            }
        }
    }

    func testInvalidLayoutsCannotReachTheEditor() {
        let valid = #"{"style":1,"x":6}"#
        for items in [#"{"style":0,"x":20}"#, #"{"style":1,"x":143}"#,
                      Array(repeating: valid, count: 7).joined(separator: ",")] {
            let data = Data(#"{"enabled":true,"items":[\#(items)]}"#.utf8)
            XCTAssertThrowsError(try Wire.decoder().decode(TreeGifts.self, from: data))
        }
    }
}
