import IOSurface
import Metal
import SwiftUI
import XCTest

@testable import HomeCore

final class WallpaperPreviewTests: XCTestCase {
    private let viewport = CGSize(width: 960, height: 540)

    func testPreviewClockFollowsTheDesktopPeriodsAndKeepsPhaseOnSwitch() {
        for (i, level) in MotionLevel.allCases.enumerated() {
            let period = [20.0, 14.0, 10.0][i]
            let initial = AuroraClock(at: 140002, level: level)
            let mid = AuroraClock(at: initial.timestamp + period / 2, level: level, after: initial)
            let end = AuroraClock(at: initial.timestamp + period, level: level, after: mid)
            XCTAssertEqual(mid.seconds - initial.seconds, 10, accuracy: 0.0001)
            XCTAssertEqual(end.seconds, initial.seconds, accuracy: 0.0001)
            XCTAssertEqual(end.amount, Double(i))
        }
        let old = AuroraClock(at: 19.98, level: .gentle)
        let next = AuroraClock(at: old.timestamp, level: .vivid, after: old)
        XCTAssertEqual(next.seconds, old.seconds)
        XCTAssertEqual(next.amount, old.amount)
        let across = AuroraClock(at: 20.05, level: .vivid, after: next)
        XCTAssertEqual(across.seconds, 0.05, accuracy: 0.0001)
        XCTAssertGreaterThan(across.amount, 0)
        XCTAssertLessThan(across.amount, 0.6)
        let settled = AuroraClock(at: 22.05, level: .vivid, after: across)
        XCTAssertEqual(settled.amount, 2, accuracy: 0.001)
    }

    func testTrialLevelIsLocalAndFallsBackForBooleanOnlyAgents() {
        var motion = PreviewMotion()
        XCTAssertEqual(motion.level(saved: nil), .gentle)
        XCTAssertEqual(motion.level(saved: .natural), .natural)
        motion.override = false
        motion.tryLevel(.vivid)
        XCTAssertEqual(motion.override, true)
        XCTAssertEqual(motion.level(saved: .natural), .vivid)
        XCTAssertEqual(motion.level(saved: nil), .gentle)
        XCTAssertEqual(PreviewMotion().level(saved: .natural), .natural)
    }

    @MainActor
    func testDetailsTrialIsLocalAndNeverChangesSaveLevel() {
        let state = PictureTests.galleryState
        var motion = PreviewMotion()
        XCTAssertEqual(motion.details(saved: false), false)
        XCTAssertEqual(motion.details(saved: true), true)
        motion.override = false
        motion.tryDetails(true)
        XCTAssertEqual(motion.override, true)
        XCTAssertEqual(motion.details(saved: state.wallpaperMotionDetails), true)
        XCTAssertNil(motion.details(saved: nil))
        XCTAssertNil(motion.saveLevel(for: .auroraFjord, in: state))
        XCTAssertEqual(motion.level(saved: state.wallpaperMotionLevel), .natural)
        motion.tryLevel(.vivid)
        XCTAssertEqual(motion.details(saved: state.wallpaperMotionDetails), true)
        XCTAssertEqual(motion.saveLevel(for: .auroraFjord, in: state), .setWallpaperMotionLevel(.vivid))
        motion.tryDetails(false)
        XCTAssertEqual(motion.details(saved: true), false)
        XCTAssertEqual(motion.saveLevel(for: .auroraFjord, in: state), .setWallpaperMotionLevel(.vivid))
        XCTAssertEqual(PreviewMotion().details(saved: true), true)
        XCTAssertEqual(state.wallpaperMotionDetails, false)
    }

    func testMotionSurfacesMatchAllHeicFramesAndCarryDisplayP3() throws {
        guard let device = MTLCreateSystemDefaultDevice() else { throw XCTSkip("Metal unavailable") }
        for (width, height, rows) in [(3840, 2160, 648), (3840, 2400, 720), (5120, 2160, 486)] {
            let frame = try XCTUnwrap(AuroraFrame(device: device, size: CGSize(width: width, height: height)))
            XCTAssertEqual(frame.texture.pixelFormat, .bgra8Unorm)
            XCTAssertEqual(frame.texture.width, 1152)
            XCTAssertEqual(frame.texture.height, rows)
            let tag = try XCTUnwrap(IOSurfaceCopyValue(frame.surface, kIOSurfaceColorSpace))
            XCTAssertEqual(CGColorSpace(propertyListPlist: tag)?.name, CGColorSpace.displayP3)
        }
    }

    @MainActor
    func testOnlyTheSelectedSceneCanSaveATrialLevel() {
        var state = PictureTests.galleryState
        var motion = PreviewMotion()
        XCTAssertNil(motion.saveLevel(for: .auroraFjord, in: state))
        motion.tryLevel(.vivid)
        for scene in WinterScene.allCases {
            state.wallpaperScene = scene.id
            for preview in WinterScene.allCases {
                XCTAssertEqual(motion.saveLevel(for: preview, in: state),
                               scene == preview ? .setWallpaperMotionLevel(.vivid) : nil)
            }
        }
        XCTAssertEqual(state.wallpaperMotionLevel, .natural)
        state.wallpaperScene = "pine-valley"
        state.wallpaperChanging = true
        XCTAssertNil(motion.saveLevel(for: .pineValley, in: state))
        state.wallpaperChanging = false
        state.wallpaperMotion = false
        XCTAssertNil(motion.saveLevel(for: .pineValley, in: state))
        state.wallpaperMotion = true
        state.wallpaperMotionScenes = []
        XCTAssertNil(motion.saveLevel(for: .pineValley, in: state))
    }

    @MainActor
    func testPlaybackIsLocalAndRequiresSupportedNightArtwork() {
        var state = PictureTests.galleryState
        var motion = PreviewMotion()
        func playback(
            _ scene: WinterScene = .auroraFjord, time: PreviewTime = .night,
            width: Int = 3840, height: Int = 2160,
            reduced: Bool = false, available: Bool = true
        ) -> Bool? {
            motion.playback(
                scene: scene, time: time, imageSize: CGSize(width: width, height: height),
                state: state, reduceMotion: reduced, available: available
            )
        }

        for scene in WinterScene.allCases {
            XCTAssertEqual(playback(scene), true)
            XCTAssertEqual(playback(scene, height: 2400), true)
            XCTAssertEqual(playback(scene, width: 5120), true)
        }
        motion.override = false
        XCTAssertEqual(playback(), false)
        state.wallpaperMotion = false
        motion.tryLevel(.vivid)
        XCTAssertEqual(playback(), true)
        motion.override = false
        motion.tryDetails(true)
        for scene in WinterScene.allCases {
            XCTAssertEqual(playback(scene), true)
            XCTAssertNil(playback(scene, time: .day))
            XCTAssertNil(playback(scene, reduced: true))
            XCTAssertNil(playback(scene, available: false))
            XCTAssertNil(playback(scene, width: 480, height: 270))
            XCTAssertNil(playback(scene, width: 1600, height: 900))
        }
        XCTAssertNil(playback(width: 0, height: 0))
        XCTAssertNil(playback(width: 5120, height: 2400))
        XCTAssertNil(playback(height: 2304))

        state.wallpaperMotionScenes = ["pine-valley"]
        XCTAssertNil(playback(.auroraFjord))
        XCTAssertEqual(playback(.pineValley), true)
        state.wallpaperMotionScenes = nil
        XCTAssertNil(playback(.pineValley))
        XCTAssertEqual(playback(.auroraFjord), true)
        motion = PreviewMotion()
        XCTAssertEqual(playback(), false)
        state.wallpaperMotion = nil
        XCTAssertNil(playback())
    }

    func testZoomTracksTheDetailAndPanningCannotExposeTheBackground() {
        var zoom = ArtworkZoom()
        zoom.scale(to: 2, at: UnitPoint(x: 0.75, y: 0.25), in: viewport)
        XCTAssertEqual(zoom.offset, CGSize(width: -240, height: 135))
        zoom.pan(by: CGSize(width: -500, height: 500), in: viewport)
        XCTAssertEqual(zoom.offset, CGSize(width: -480, height: 270))
        zoom.pan(by: CGSize(width: 2000, height: -1800), in: viewport)
        XCTAssertEqual(zoom.offset, CGSize(width: 480, height: -270))
        zoom.scale(to: 8, in: viewport)
        XCTAssertEqual(zoom.factor, 3)
        zoom.scale(to: 0.5, in: viewport)
        XCTAssertEqual(zoom, ArtworkZoom())
    }

    @MainActor
    func testPreviewFitsWithinTheCurrentScreen() {
        for (frame, visible) in [
            (CGSize(width: 800, height: 600), CGSize(width: 800, height: 540)),
            (CGSize(width: 1024, height: 768), CGSize(width: 1024, height: 660)),
            (CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 860)),
            (CGSize(width: 1280, height: 800), CGSize(width: 1280, height: 720)),
            (CGSize(width: 1920, height: 1080), CGSize(width: 1810, height: 1050)),
            (CGSize(width: 2560, height: 1440), CGSize(width: 2560, height: 1350)),
            (CGSize(width: 3440, height: 1440), CGSize(width: 3440, height: 1350))
        ] {
            let size = WallpaperPreview.previewSize(frame: frame, visible: visible)
            XCTAssertEqual(size.width / size.height, frame.width / frame.height, accuracy: 0.0001)
            XCTAssertGreaterThan(size.width, 460)
            XCTAssertLessThanOrEqual(size.width, min(1280, visible.width - 80))
            XCTAssertLessThanOrEqual(size.height + 156, visible.height)
        }
    }
}
