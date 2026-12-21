import CoreGraphics
import XCTest

@testable import HomeCore

final class HomeWindowTests: XCTestCase {
    private let macbookVisible = CGRect(x: 0, y: 0, width: 1512, height: 949)

    func testSavedShortFrameGrowsToIdealKeepingTopEdge() {
        let saved = CGRect(x: 60, y: 389, width: 460, height: 448)
        let frame = HomeWindow.openingFrame(saved: saved, visible: macbookVisible)
        XCTAssertEqual(frame, CGRect(x: 60, y: 77, width: 520, height: 760))
        XCTAssertEqual(frame.maxY, saved.maxY)
    }

    func testSavedShortFrameNearBottomSlidesUpIntoMargin() {
        let saved = CGRect(x: 60, y: 100, width: 520, height: 448)
        let frame = HomeWindow.openingFrame(saved: saved, visible: macbookVisible)
        XCTAssertEqual(frame, CGRect(x: 60, y: 24, width: 520, height: 760))
    }

    func testSavedTallFrameIsPreservedWhenWithinUsableHeightAndCappedWhenTooTall() {
        // 949pt visible frame has 901pt usable height (24pt margin top and bottom).
        let tallFit = CGRect(x: 60, y: 40, width: 520, height: 850)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: tallFit, visible: macbookVisible),
            CGRect(x: 60, y: 40, width: 520, height: 850)
        )

        let tallerThanUsable = CGRect(x: 60, y: 0, width: 520, height: 940)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: tallerThanUsable, visible: macbookVisible),
            CGRect(x: 60, y: 24, width: 520, height: 901)
        )

        // 949pt screen with a 70pt Dock leaves 879pt visible (831pt usable); 900pt is capped.
        let dockedVisible = CGRect(x: 0, y: 70, width: 1512, height: 879)
        let tallOnDocked = CGRect(x: 60, y: 30, width: 520, height: 900)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: tallOnDocked, visible: dockedVisible),
            CGRect(x: 60, y: 94, width: 520, height: 831)
        )
    }

    func testNoSavedFrameCentersAtIdealHeight() {
        let frame = HomeWindow.openingFrame(saved: nil, visible: macbookVisible)
        XCTAssertEqual(frame, CGRect(x: 496, y: 94, width: 520, height: 760))
    }

    func testSmallScreenCapsHeightBelowIdeal() {
        let smallVisible = CGRect(x: 0, y: 0, width: 1280, height: 700)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: nil, visible: smallVisible),
            CGRect(x: 380, y: 24, width: 520, height: 652)
        )
        let saved = CGRect(x: 100, y: 150, width: 520, height: 448)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: saved, visible: smallVisible),
            CGRect(x: 100, y: 24, width: 520, height: 652)
        )
    }

    func testSavedFramePartlyOffScreenClampsInsideUsableArea() {
        let topRight = CGRect(x: 1300, y: 700, width: 520, height: 448)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: topRight, visible: macbookVisible),
            CGRect(x: 992, y: 165, width: 520, height: 760)
        )

        let shiftedVisible = CGRect(x: -1440, y: 40, width: 1440, height: 900)
        let bottomLeft = CGRect(x: -1600, y: -200, width: 520, height: 448)
        XCTAssertEqual(
            HomeWindow.openingFrame(saved: bottomLeft, visible: shiftedVisible),
            CGRect(x: -1440, y: 64, width: 520, height: 760)
        )
    }
}
