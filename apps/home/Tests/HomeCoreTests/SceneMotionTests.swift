import XCTest

@testable import HomeCore

final class SceneMotionTests: XCTestCase {
    func testChangingDetailsPreservesClockAndCanReverseMidFade() {
        let initial = AuroraClock(at: 0, level: .natural)
        XCTAssertEqual(initial.detailMix, 0)
        let partial = AuroraClock(at: 0.175, level: .natural, details: true, after: initial)
        XCTAssertEqual(partial.detailMix, 0.5, accuracy: 0.0001)
        let back = AuroraClock(at: 0.35, level: .natural, details: false, after: partial)
        XCTAssertEqual(back.detailMix, 0)
        let full = AuroraClock(at: 1, level: .natural, details: true, after: back)
        XCTAssertEqual(full.detailMix, 1)
        XCTAssertEqual(full.seconds, AuroraClock(at: 1, level: .natural).seconds, accuracy: 0.0001)
    }

    func testTheSlowLapFollowsTheDesktopAndTheSceneFadesIn() {
        var clock = AuroraClock(at: 899, level: .natural)
        XCTAssertEqual(clock.lap, 899.0 / 900, accuracy: 1e-9)
        XCTAssertEqual(clock.arrival, 0)
        clock = AuroraClock(at: 899.75, level: .natural, after: clock)
        XCTAssertEqual(clock.arrival, 0.5, accuracy: 1e-9)
        clock = AuroraClock(at: 901, level: .natural, after: clock)
        XCTAssertEqual(clock.lap, 1.0 / 900, accuracy: 1e-9)
        XCTAssertEqual(clock.arrival, 1)
        func pace(_ level: MotionLevel, drift: Double) -> Double {
            let start = AuroraClock(at: 0, level: level, drift: drift)
            return 900 * AuroraClock(at: 1, level: level, drift: drift, after: start).lap
        }
        XCTAssertEqual(pace(.gentle, drift: 0), 0.8, accuracy: 1e-9)
        XCTAssertEqual(pace(.vivid, drift: 1), 1.2 * 2.8, accuracy: 1e-9)
    }

    func testPreviewUsesTheSameShaderCodesAsTheDesktop() {
        XCTAssertEqual(WinterScene.auroraFjord.motionCode, 0)
        XCTAssertEqual(WinterScene.alpineVillage.motionCode, 1)
        XCTAssertEqual(WinterScene.pineValley.motionCode, 2)
        XCTAssertEqual(WinterScene.lanternBridge.motionCode, 3)
    }

    func testOnlyTheWideBridgeHasTwoExtraLanterns() {
        for width: CGFloat in [3840, 5120] {
            XCTAssertEqual(WinterScene.alpineVillage.lightGeometry(width: width)?.instances, 16)
            XCTAssertEqual(WinterScene.pineValley.lightGeometry(width: width)?.instances, 16)
            XCTAssertEqual(WinterScene.lanternBridge.lightGeometry(width: width)?.instances, width == 5120 ? 18 : 16)
            XCTAssertEqual(WinterScene.auroraFjord.lightGeometry(width: width)?.instances, 6)
            XCTAssertNil(WinterScene.auroraFjord.lightGeometry(width: width, time: .day))
            XCTAssertEqual(WinterScene.alpineVillage.lightGeometry(width: width, time: .day)?.instances, 16)
        }
    }

    func testLighthouseFlashMatchesDesktopPeriodAndReduceMotion() {
        XCTAssertEqual(AuroraClock.lighthouseFlash(at: 0), 1, accuracy: 1e-6)
        XCTAssertEqual(AuroraClock.lighthouseFlash(at: 1.5), 0.125, accuracy: 1e-6)
        XCTAssertEqual(AuroraClock.lighthouseFlash(at: 6), 1, accuracy: 1e-6)
        XCTAssertLessThan(AuroraClock.lighthouseFlash(at: 3), 1e-6)
        XCTAssertEqual(AuroraClock.lighthouseFlash(at: -0.5), AuroraClock.lighthouseFlash(at: 5.5), accuracy: 1e-6)
        let steps = Int(AuroraClock.lighthousePeriod * 15)
        for i in 0..<steps {
            let curr = AuroraClock.lighthouseFlash(at: Double(i) / 15)
            let next = AuroraClock.lighthouseFlash(at: Double((i + 1) % steps) / 15)
            XCTAssertLessThanOrEqual(abs(next - curr), 0.06)
        }
        for t in [0.0, 1.5, 3.0, 4.5, 6.0] {
            XCTAssertEqual(AuroraClock.lighthouseFlash(at: t, reduceMotion: true), AuroraClock.lighthouseReducedLevel)
        }
    }

    @MainActor
    func testWindChangeContinuesTheCurrentWave() {
        for (i, name) in ["Calm", "Breeze", "Windy", "Blizzard"].enumerated() {
            XCTAssertEqual(AuroraPreview.drift(for: name), Double(i) / 3)
        }
        let calm = AuroraClock(at: 1, level: .natural, drift: 0)
        let next = AuroraClock(at: 1, level: .natural, drift: 1, after: calm)
        XCTAssertEqual(next.drift, 0)
        let turning = AuroraClock(at: 1.8, level: .natural, drift: 1, after: next)
        XCTAssertEqual(turning.drift, 0.63212, accuracy: 0.001)
        let steady = AuroraClock(at: 9, level: .natural, drift: 1, after: turning)
        XCTAssertEqual(steady.drift, 1, accuracy: 0.001)
        XCTAssertEqual(steady.seconds, AuroraClock(at: 9, level: .natural).seconds, accuracy: 1e-6)
    }
}
