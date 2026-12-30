import AppKit
import SwiftUI
import XCTest

@testable import HomeCore

@MainActor
final class SettingsTabsTests: XCTestCase {
    func testStatusScreensFillTheWindowBelowTheHiddenTitleBar() throws {
        for scheme in [ColorScheme.dark, .light] {
            for agent in [Agent(path: ""), Agent(path: "/tmp/mistle-window-layout-test.sock")] {
                let view = SettingsView(agent: agent).environment(\.colorScheme, scheme)
                let host = NSHostingView(rootView: view)
                let window = NSWindow(
                    contentRect: CGRect(x: 0, y: 0, width: 520, height: 420),
                    styleMask: [.titled, .closable, .miniaturizable, .fullSizeContentView],
                    backing: .buffered, defer: false
                )
                window.titleVisibility = .hidden
                window.titlebarAppearsTransparent = true
                window.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
                window.contentView = host
                for height: CGFloat in [420, 445, 760, 800, 445] {
                    window.setFrame(CGRect(x: 0, y: 0, width: 520, height: height), display: false)
                    host.layoutSubtreeIfNeeded()
                    XCTAssertFalse(window.isVisible)
                    XCTAssertEqual(host.bounds.height, height)
                    let image = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                    host.cacheDisplay(in: host.bounds, to: image)
                    let x = image.pixelsWide / 5
                    let canvas = try XCTUnwrap(image.colorAt(x: x, y: image.pixelsHigh / 5))
                    XCTAssertEqual(canvas.alphaComponent, 1, accuracy: 0.01)
                    XCTAssertEqual(image.colorAt(x: x, y: image.pixelsHigh - 1), canvas,
                                   "Exposed window background at height \(height) in \(scheme)")
                }
            }
        }
    }

    func testBreakPresetsAndCustomMinutesRespectTheAgentLimit() throws {
        var state = PictureTests.state
        XCTAssertNil(BreakControls(state))
        state.breakMaxMinutes = 1440
        let controls = try XCTUnwrap(BreakControls(state))
        XCTAssertEqual(controls.presets, [10, 30, 60])
        XCTAssertNil(controls.status(in: .gmt))
        for minutes in [1, 17, 60, 1440] {
            XCTAssertEqual(controls.start(" \(minutes) "), .startBreak(minutes: minutes))
        }
        for invalid in ["", " ", "0", "-1", "+1", "1.5", "1e2", "1441", "10 min", String(repeating: "9", count: 40)] {
            XCTAssertNil(controls.start(invalid), invalid)
        }
        state.breakMaxMinutes = 30
        XCTAssertEqual(BreakControls(state)?.presets, [10, 30])
        XCTAssertNil(BreakControls(state)?.start("31"))
    }

    func testBreakShowsLocalEndTimeAndPreservesAnOverlappingPause() throws {
        var state = PictureTests.state
        state.breakMaxMinutes = 1440
        state.breakUntilMs = 1_797_345_000_000
        state.paused = true
        state.pausedManually = false
        state.hesperRunning = false
        state.hesperAvailable = false
        XCTAssertEqual(VisitorControls(state)?.status, "Resume effects to invite Hesper.")
        let zone = try XCTUnwrap(TimeZone(secondsFromGMT: 10 * 3600))
        XCTAssertEqual(BreakControls(state)?.status(in: zone), "Effects resume at 00:30")
        state.pausedManually = true
        XCTAssertEqual(BreakControls(state)?.status(in: zone), "Break ends at 00:30")
    }

    func testObjectCapabilities() throws {
        var state = PictureTests.state
        state.wallpaperAvailable = false
        let legacy: [SettingsTab] = [.snow, .wallpaper, .general]
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.treeSize = 100
        state.snowplowAuto = false
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.snowplowRunning = false
        state.snowplowAvailable = false
        XCTAssertEqual(SettingsTab.available(in: state), [.snow, .objects, .wallpaper, .general])
        state.snowplowAuto = nil
        XCTAssertEqual(SettingsTab.available(in: state), legacy)
        state.tree = TreeDesign()
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
    }

    func testCatNeedsBothPreferencesToShowObjects() throws {
        var state = PictureTests.state
        state.catEnabled = false
        XCTAssertFalse(SettingsTab.available(in: state).contains(.objects))
        state.catCoat = .white
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        let controls = try XCTUnwrap(CatControls(state))
        XCTAssertFalse(controls.enabled)
        XCTAssertEqual(controls.coat, .white)
        state.catEnabled = nil
        XCTAssertFalse(SettingsTab.available(in: state).contains(.objects))
    }

    func testThePurrCarriesTheNameOfTheCat() throws {
        var state = PictureTests.state
        state.catEnabled = true
        state.catCoat = .grey
        for (name, title) in [("Kiri", "Kiri’s Purr"), ("Boris", "Boris’s Purr"), (nil, "The Cat’s Purr")] {
            state.catName = name
            XCTAssertEqual(CatControls(state)?.purrTitle, title)
        }
    }

    func testVisitorCapabilityAppearsAndDisappears() {
        var state = PictureTests.state
        state.hesperRunning = false
        XCTAssertFalse(SettingsTab.available(in: state).contains(.objects))
        state.hesperAvailable = false
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        state.hesperRunning = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testWindowLayerAloneMakesObjectsAvailable() {
        var state = PictureTests.state
        state.paused = true
        for layer in ObjectLayer.allCases {
            state.objectLayer = layer
            XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        }
        state.objectLayer = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testSnowmanStyleAloneMakesObjectsAvailable() {
        var state = PictureTests.state
        state.snowmanStyle = .plain
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        state.snowmanStyle = nil
        XCTAssertEqual(SettingsTab.objects.resolved(in: SettingsTab.available(in: state)), .snow)
    }

    func testSnowballRemovalAndObjectWarning() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        XCTAssertNil(SnowballRemoval(state))
        state.windResting = false
        XCTAssertTrue(try XCTUnwrap(SnowballRemoval(state)).offerAll)
        state.windResting = nil
        state.objectsError = "Couldn’t save desktop positions. There’s no space left on this Mac."
        XCTAssertTrue(SettingsTab.available(in: state).contains(.objects))
        state.snowballs = Snowballs(loose: 0, snowmen: 0)
        XCTAssertTrue(try XCTUnwrap(SnowballRemoval(state)).empty)
        state.snowballs = Snowballs(loose: 0, snowmen: 1)
        let single = try XCTUnwrap(SnowballRemoval(state))
        XCTAssertFalse(single.empty)
        XCTAssertFalse(single.offerAll)
        XCTAssertTrue(single.message.contains("under your pointer"))
        state.snowballs = Snowballs(loose: 1, snowmen: 1)
        let multiple = try XCTUnwrap(SnowballRemoval(state))
        XCTAssertTrue(multiple.offerAll)
        XCTAssertTrue(multiple.message.contains("disconnected screens"))
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        try render(.objects, state: state, width: 340, height: 560, name: "objects_warning")
        state.screens.removeLast()
        XCTAssertFalse(try XCTUnwrap(SnowballRemoval(state)).offerAll)
    }

    func testSnowballUndoFollowsTheRemovedScreensAndSurvivesPartialRestore() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.snowballs = Snowballs(loose: 0, snowmen: 0)
        XCTAssertNil(SnowballUndo(state))
        state.undoSnowballs = Snowballs(loose: 2, snowmen: 1)
        XCTAssertFalse(try XCTUnwrap(SnowballUndo(state)).canRestore)
        state.screens[1].undoSnowballs = Snowballs(loose: 0, snowmen: 1)
        XCTAssertFalse(try XCTUnwrap(SnowballUndo(state)).canRestore)
        state.screens[0].undoSnowballs = Snowballs(loose: 2, snowmen: 0)
        let partial = try XCTUnwrap(SnowballUndo(state))
        XCTAssertTrue(partial.canRestore)
        XCTAssertTrue(partial.message.contains("2 snowballs"))
        try render(.objects, state: state, width: 340, height: 640, name: "objects_undo")
        state.screens[0].undoSnowballs = nil
        state.restoredSnowballs = Snowballs(loose: 2, snowmen: 0)
        state.undoSnowballs = state.screens[1].undoSnowballs
        try render(.objects, state: state, width: 340, height: 640, name: "objects_restored")
        XCTAssertFalse(try XCTUnwrap(SnowballUndo(state)).canRestore)
        state.screens[1].on = true
        XCTAssertEqual(SnowballUndo(state)?.message, "Restore 1 snowman.")
        state.undoSnowballs = nil
        XCTAssertNil(SnowballUndo(state))
    }

    func testCrashReportInGeneralAtCompactWidths() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.crashReportMs = 1_797_345_000_000
        try render(.general, state: state, width: 340, height: 640, name: "general_report")
        try render(.general, state: state, height: 640, name: "general_report_wide")
    }

    func testSnowballHintsAndButtonAvailability() throws {
        var state = PictureTests.state
        XCTAssertNil(SnowballControls.hint(for: nil))
        XCTAssertNil(SnowballControls(state))

        state.snowballs = Snowballs(loose: 0, snowmen: 0)
        XCTAssertEqual(SettingsTab.available(in: state), SettingsTab.allCases)
        let none = try XCTUnwrap(SnowballControls(state))
        XCTAssertEqual(none.hint, "Press Make a Snowball to drop one on your desktop.")
        XCTAssertTrue(none.canMake)
        XCTAssertFalse(none.canStack)
        XCTAssertFalse(none.canSeparate)
        XCTAssertTrue(none.makeHint.contains("screen under the pointer"))
        XCTAssertTrue(none.stackHint.contains("screen under the pointer"))
        XCTAssertTrue(none.separateHint.contains("screen under the pointer"))

        state.snowballs = Snowballs(loose: 1, snowmen: 0)
        let one = try XCTUnwrap(SnowballControls(state))
        XCTAssertEqual(one.hint, "Roll it through snow to grow it, then make a second snowball.")
        XCTAssertTrue(one.canMake)
        XCTAssertFalse(one.canStack)
        XCTAssertFalse(one.canSeparate)

        for loose in [2, 5] {
            state.snowballs = Snowballs(loose: loose, snowmen: 0)
            let ready = try XCTUnwrap(SnowballControls(state))
            XCTAssertEqual(ready.hint, "Drop one snowball onto another, or press Stack Snowballs.")
            XCTAssertTrue(ready.canMake)
            XCTAssertTrue(ready.canStack)
            XCTAssertFalse(ready.canSeparate)
            XCTAssertTrue(ready.stackHint.contains("screen under the pointer"))
        }

        state.snowballs = Snowballs(loose: 0, snowmen: 1)
        let snowman = try XCTUnwrap(SnowballControls(state))
        XCTAssertEqual(snowman.hint, "Lift the top ball off a snowman to take it apart.")
        XCTAssertTrue(snowman.canMake)
        XCTAssertFalse(snowman.canStack)
        XCTAssertTrue(snowman.canSeparate)
        XCTAssertTrue(snowman.separateHint.contains("screen under the pointer"))

        state.snowballs = Snowballs(loose: 1, snowmen: 1)
        let both = try XCTUnwrap(SnowballControls(state))
        XCTAssertEqual(both.hint, "Lift the top ball off a snowman to take it apart.")
        XCTAssertTrue(both.canMake)
        XCTAssertTrue(both.canStack)
        XCTAssertTrue(both.canSeparate)

        state.paused = true
        let paused = try XCTUnwrap(SnowballControls(state))
        XCTAssertFalse(paused.canMake)
        XCTAssertFalse(paused.canStack)
        XCTAssertFalse(paused.canSeparate)

        state.paused = false
        state.screens = [
            Screen(key: "a", name: "Built-in", on: false),
            Screen(key: "b", name: "External", on: false),
        ]
        let allOff = try XCTUnwrap(SnowballControls(state))
        XCTAssertFalse(allOff.canMake)
        XCTAssertFalse(allOff.canStack)
        XCTAssertFalse(allOff.canSeparate)
    }

    private var twinDisplays: AgentState {
        var state = PictureTests.state
        let one = Snowballs(loose: 1, snowmen: 0)
        state.screens = [
            Screen(key: "left", name: "Studio Display", on: true, snowballs: one),
            Screen(key: "right", name: "Studio Display", on: true, snowballs: one),
        ]
        state.snowballs = Snowballs(loose: 2, snowmen: 0)
        return state
    }

    func testOneLooseBallPerScreenNeverEnablesStack() throws {
        var state = twinDisplays
        for display in state.screens {
            let controls = try XCTUnwrap(SnowballControls(state, selected: display.key))
            XCTAssertEqual(controls.screen?.key, display.key)
            XCTAssertTrue(controls.canMake)
            XCTAssertFalse(controls.canStack)
            XCTAssertFalse(controls.canSeparate)
            XCTAssertEqual(controls.hint, SnowballControls.hint(for: display.snowballs))
            XCTAssertFalse(controls.stackHint.contains("pointer"))
            let removal = try XCTUnwrap(SnowballRemoval(state, screen: controls.screen))
            XCTAssertEqual(removal.buttonTitle, "Remove 1 Snowball…")
            XCTAssertTrue(removal.offerAll)
            XCTAssertFalse(removal.message.contains("pointer"))
        }
        for i in state.screens.indices { state.screens[i].snowballs = nil }
        let legacy = try XCTUnwrap(SnowballControls(state, selected: "right"))
        XCTAssertTrue(legacy.screens.isEmpty)
        XCTAssertNil(legacy.screen)
        XCTAssertTrue(legacy.canStack)
        XCTAssertTrue(legacy.stackHint.contains("screen under the pointer"))
    }

    func testSnowballSelectionUsesTheSameScreenForActionsAndRemoval() throws {
        var state = twinDisplays
        state.screens[0].snowballs = Snowballs(loose: 0, snowmen: 0)
        state.screens[1].snowballs = Snowballs(loose: 1, snowmen: 1)
        state.snowballs = state.screens[1].snowballs
        let left = try XCTUnwrap(SnowballControls(state))
        XCTAssertEqual(left.screen?.key, "left")
        XCTAssertFalse(left.canStack)
        XCTAssertFalse(left.canSeparate)
        let elsewhere = try XCTUnwrap(SnowballRemoval(state, screen: left.screen))
        XCTAssertFalse(elsewhere.empty)
        XCTAssertFalse(elsewhere.offerHere)
        XCTAssertTrue(elsewhere.offerAll)
        XCTAssertEqual(elsewhere.buttonTitle, "Remove Snowballs…")
        XCTAssertFalse(elsewhere.message.contains("This Screen"))
        var changed = state
        changed.snowballs?.loose += 1
        XCTAssertNotEqual(elsewhere, SnowballRemoval(changed, screen: left.screen))

        let right = try XCTUnwrap(SnowballControls(state, selected: "right"))
        XCTAssertTrue(right.canStack)
        XCTAssertTrue(right.canSeparate)
        XCTAssertEqual(right.screen?.name, "Studio Display (2)")
        let removal = try XCTUnwrap(SnowballRemoval(state, screen: right.screen))
        XCTAssertFalse(removal.offerAll)
        XCTAssertEqual(removal.buttonTitle, "Remove 1 Snowball and 1 Snowman…")
        XCTAssertTrue(removal.message.contains("Studio Display (2)"))

        state.screens.reverse()
        state.screens[0].pausedReason = "Paused during Mission Control."
        let paused = try XCTUnwrap(SnowballControls(state, selected: "right"))
        XCTAssertEqual(paused.screen?.key, "right")
        XCTAssertEqual(paused.screen?.name, right.screen?.name)
        XCTAssertEqual(paused.hint, state.screens[0].pausedReason)
        XCTAssertFalse(paused.canMake)
        XCTAssertFalse(paused.canStack)
        XCTAssertFalse(paused.canSeparate)
        XCTAssertFalse(try XCTUnwrap(SnowballRemoval(state, screen: paused.screen)).empty)
        state.screens[0].on = false
        let single = try XCTUnwrap(SnowballControls(state, selected: "right"))
        XCTAssertEqual(single.screens.map(\.key), ["left"])
        XCTAssertEqual(single.screen?.key, "left")
        state.screens[1].on = false
        let off = try XCTUnwrap(SnowballControls(state))
        XCTAssertNil(off.screen)
        XCTAssertFalse(off.canMake)
        // Snowballs on a screen turned off in Snow stay removable from All Screens.
        let offRemoval = try XCTUnwrap(SnowballRemoval(state, screen: off.screen))
        XCTAssertFalse(offRemoval.empty)
        XCTAssertFalse(offRemoval.offerHere)
        XCTAssertTrue(offRemoval.offerAll)
        for i in state.screens.indices { state.screens[i].snowballs = Snowballs(loose: 0, snowmen: 0) }
        // Snowballs left only on a disconnected screen still offer All Screens.
        let offlineOnly = try XCTUnwrap(SnowballRemoval(state, screen: off.screen))
        XCTAssertFalse(offlineOnly.empty)
        XCTAssertFalse(offlineOnly.offerHere)
        XCTAssertTrue(offlineOnly.offerAll)
        XCTAssertEqual(offlineOnly.buttonTitle, "Remove Snowballs…")
        XCTAssertTrue(offlineOnly.message.contains("disconnected screens"))
        state.snowballs = Snowballs(loose: 0, snowmen: 0)
        XCTAssertTrue(try XCTUnwrap(SnowballRemoval(state, screen: off.screen)).empty)

        // With one connected display, snowballs on a disconnected display still enable All Screens.
        var singleDisplay = PictureTests.state
        singleDisplay.screens = [
            Screen(key: "only", name: "Built-in Retina Display", on: true, snowballs: Snowballs(loose: 0, snowmen: 0)),
        ]
        singleDisplay.snowballs = Snowballs(loose: 2, snowmen: 0)
        let disconnected = try XCTUnwrap(SnowballRemoval(singleDisplay, screen: singleDisplay.screens[0]))
        XCTAssertFalse(disconnected.empty)
        XCTAssertFalse(disconnected.offerHere)
        XCTAssertTrue(disconnected.offerAll)
        XCTAssertEqual(disconnected.buttonTitle, "Remove Snowballs…")
        XCTAssertFalse(disconnected.message.contains("This Screen"))
        XCTAssertTrue(disconnected.message.contains("All Screens"))

        singleDisplay.screens[0].snowballs = Snowballs(loose: 1, snowmen: 0)
        singleDisplay.snowballs = Snowballs(loose: 3, snowmen: 0)
        let hereAndDisconnected = try XCTUnwrap(SnowballRemoval(singleDisplay, screen: singleDisplay.screens[0]))
        XCTAssertTrue(hereAndDisconnected.offerHere)
        XCTAssertTrue(hereAndDisconnected.offerAll)
        XCTAssertEqual(hereAndDisconnected.buttonTitle, "Remove 1 Snowball…")
    }

    func testMakeChecksTheLimitOnTheSelectedScreen() throws {
        var state = twinDisplays
        state.screens[0].snowballs = Snowballs(loose: 24, snowmen: 0)
        state.snowballs = Snowballs(loose: 25, snowmen: 0)
        let left = try XCTUnwrap(SnowballControls(state, selected: "left"))
        XCTAssertFalse(left.canMake)
        XCTAssertTrue(left.canStack)
        let right = try XCTUnwrap(SnowballControls(state, selected: "right"))
        XCTAssertTrue(right.canMake)
        XCTAssertFalse(right.canStack)
    }

    func testSnowballScreenPicker() throws {
        _ = NSApplication.shared
        var state = twinDisplays
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        try render(.objects, state: state, height: 490, name: "objects_screens")
        state.screens.reverse()
        state.screens[0].snowballs = Snowballs(loose: 1, snowmen: 1)
        state.snowballs = Snowballs(loose: 2, snowmen: 1)
        try render(.objects, state: state, width: 340, height: 580, name: "objects_screens_narrow")
        var paused = state
        paused.screens[0].pausedReason = "Paused while an app is in full screen."
        try render(.objects, state: paused, height: 490, name: "objects_screens_paused")
        let picker = try snapshot(.objects, state: state, width: 340, height: 320)
        state.screens[1].on = false
        let single = try snapshot(.objects, state: state, width: 340, height: 320)
        XCTAssertNotEqual(picker, single)
        state.screens.removeLast()
        XCTAssertEqual(single, try snapshot(.objects, state: state, width: 340, height: 320))
    }

    func testRestingWindPausedReasonAndSnowballHintRenderVisibly() throws {
        _ = NSApplication.shared
        var snow = PictureTests.state
        snow.windResting = false
        let steady = try snapshot(.snow, state: snow, height: 640)
        snow.windResting = true
        let resting = try snapshot(.snow, state: snow, height: 640)
        XCTAssertNotEqual(steady, resting, "Resting wind footnote should appear when windResting is true")

        // Automatic weather has no chosen wind to rest or to keep, and no chosen density.
        snow.snowfall = true
        snow.automaticWeather = true
        let automatic = try snapshot(.snow, state: snow, height: 640)
        snow.windResting = false
        snow.density = "Heavy"
        snow.wind = "Calm"
        XCTAssertEqual(automatic, try snapshot(.snow, state: snow, height: 640))
        snow.automaticWeather = false
        XCTAssertNotEqual(automatic, try snapshot(.snow, state: snow, height: 640))
        snow = PictureTests.state

        snow.windResting = false
        snow.screens = [
            Screen(
                key: "610-a050-0", name: "Built-in Retina Display", on: true,
                pausedReason: "Paused while an app is in full screen."
            ),
            Screen(key: "4c2d-7193-4b0e1a2f", name: "LG UltraFine", on: false),
        ]
        let withReason = try snapshot(.snow, state: snow, height: 640)
        XCTAssertNotEqual(steady, withReason, "Per-screen pausedReason should appear next to an enabled display")

        // A screen turned off must not display a pause reason.
        snow.screens = [
            Screen(key: "610-a050-0", name: "Built-in Retina Display", on: true),
            Screen(
                key: "4c2d-7193-4b0e1a2f", name: "LG UltraFine", on: false,
                pausedReason: "Paused while an app is in full screen."
            ),
        ]
        XCTAssertEqual(steady, try snapshot(.snow, state: snow, height: 640))

        // Objects tab changes across omitted, none, one, two loose, and snowman states.
        var objects = PictureTests.state
        objects.objectLayer = .behind
        objects.snowmanStyle = .topHat
        let states: [Snowballs?] = [
            nil,
            Snowballs(loose: 0, snowmen: 0),
            Snowballs(loose: 1, snowmen: 0),
            Snowballs(loose: 2, snowmen: 0),
            Snowballs(loose: 0, snowmen: 1),
        ]
        var rendered: [Data] = []
        for counts in states {
            objects.snowballs = counts
            rendered.append(try snapshot(.objects, state: objects, height: 640))
        }
        XCTAssertEqual(Set(rendered).count, states.count, "Each snowball state should render distinctly")
    }

    func testVisitorAndSnowplowTransitions() throws {
        var state = PictureTests.state
        state.snowplowAuto = true
        state.snowplowRunning = false
        state.snowplowAvailable = true
        state.hesperRunning = false
        state.hesperAvailable = true
        let ready = try XCTUnwrap(VisitorControls(state))
        XCTAssertNil(ready.status)
        XCTAssertTrue(ready.hint.contains("one screen"))

        state.hesperRunning = true
        XCTAssertEqual(VisitorControls(state)?.status, "Hesper is visiting…")
        let plow = try XCTUnwrap(SnowplowControls(state))
        XCTAssertEqual(plow.status, "Wait for Hesper to finish visiting.")
        XCTAssertTrue(plow.automatic)
        state.hesperAvailable = false
        XCTAssertEqual(VisitorControls(state)?.status, "Waiting for snow on an active display.")
        state.hesperAvailable = true
        XCTAssertEqual(VisitorControls(state)?.status, "Hesper is visiting…")
        state.paused = true
        XCTAssertEqual(VisitorControls(state)?.status, "Resume effects to invite Hesper.")
        state.hesperRunning = false
        XCTAssertEqual(VisitorControls(state)?.status, "Resume effects to invite Hesper.")
        state.paused = false
        state.hesperAvailable = false
        XCTAssertEqual(VisitorControls(state)?.status, "Waiting for snow on an active display.")
        state.snowplowRunning = true
        let blocked = try XCTUnwrap(VisitorControls(state))
        XCTAssertEqual(blocked.status, "Wait for the snowplow to finish.")
        XCTAssertTrue(blocked.hint.isEmpty, "A disabled action's status must be separate from optional VoiceOver hints")
        state.snowplowRunning = false
        state.hesperAvailable = true
        let recovered = try XCTUnwrap(VisitorControls(state))
        XCTAssertNil(recovered.status)
        XCTAssertEqual(recovered.hint, ready.hint)
        XCTAssertNil(try XCTUnwrap(SnowplowControls(state)).status)
    }

    func testKnownPauseReasonsReplaceGenericWaitingMessage() throws {
        var state = PictureTests.state
        state.snowplowAuto = false
        state.snowplowRunning = false
        state.snowplowAvailable = false
        state.hesperRunning = false
        state.hesperAvailable = false

        let cases: [(status: String, expected: String)] = [
            ("Off on every screen", "Turn on a display in Snow."),
            ("Paused for game", "Paused while a game is active."),
            ("Paused for game. Settings not saved", "Paused while a game is active."),
            ("Paused for thermal limit", "Paused while this Mac cools down."),
            ("Paused for full screen", "Paused while an app is in full screen."),
            ("Paused for Mission Control", "Paused during Mission Control."),
            ("Starting", "Waiting for displays to start."),
            ("Paused", "Effects are paused on every display."),
            ("Snowing", "Waiting for snow on an active display."),
        ]
        for (status, expected) in cases {
            state.status = status
            XCTAssertEqual(SnowplowControls(state)?.status, expected, "snowplow for \(status)")
            XCTAssertEqual(VisitorControls(state)?.status, expected, "visitor for \(status)")
        }

        state.status = "Snowing"
        state.screens = [
            Screen(key: "a", name: "Built-in", on: false),
            Screen(key: "b", name: "External", on: false),
        ]
        XCTAssertEqual(SnowplowControls(state)?.status, "Turn on a display in Snow.")
        XCTAssertEqual(VisitorControls(state)?.status, "Turn on a display in Snow.")
    }

    func testTourStoreRemembersCompletionInHomeDefaults() throws {
        // macOS keeps an emptied preferences file, so one name serves every run.
        let suite = "app.getmistle.mistle.home.tests"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }

        let store = TourStore(defaults: defaults)
        XCTAssertFalse(store.completed)
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: []))
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: ["Home", "--tour"]))

        store.markCompleted()
        XCTAssertTrue(store.completed)
        XCTAssertFalse(store.shouldShowOnLaunch(arguments: []))
        XCTAssertTrue(store.shouldShowOnLaunch(arguments: ["Home", "--tour"]))
    }

    func testAppVersionReadsBundleInfoAndFallsBack() {
        XCTAssertEqual(AppVersion.current, AppVersion.fallback)
        XCTAssertEqual(AppVersion.fallback.displayString, "0.0.0 (dev)")
        let parsed = AppVersion.from(info: [
            "CFBundleShortVersionString": "1.2.3",
            "CFBundleVersion": "45",
        ])
        XCTAssertEqual(parsed, AppVersion(version: "1.2.3", build: "45"))
        XCTAssertEqual(parsed.displayString, "1.2.3 (45)")
        let blank = AppVersion.from(info: [
            "CFBundleShortVersionString": "  ",
            "CFBundleVersion": "",
        ])
        XCTAssertEqual(blank, AppVersion.fallback)
    }

    func testPrivacySectionCoversRequiredDisclosures() {
        let text = PrivacySection(cat: "Pati", hasUpdates: true).items.map { "\($0.title): \($0.detail)" }.joined(separator: "\n").lowercased()
        for phrase in ["positions", "app names", "titles", "pointer", "left mouse button", "frontmost", "power", "thermal", "local time", "idle time", "microphone"] {
            XCTAssertTrue(text.contains(phrase), "Missing privacy disclosure for '\(phrase)'")
        }
    }

    func testSelectionSurvivesUpdatesUnlessTabDisappears() throws {
        var state = PictureTests.galleryState
        state.tree = TreeDesign()
        state.paused = true
        for tab in SettingsTab.allCases {
            XCTAssertEqual(tab.resolved(in: SettingsTab.available(in: state)), tab)
        }
        state.tree = nil
        let tabs = SettingsTab.available(in: state)
        XCTAssertEqual(SettingsTab.objects.resolved(in: tabs), .snow)
        XCTAssertEqual(SettingsTab.wallpaper.resolved(in: tabs), .wallpaper)
        XCTAssertEqual(SettingsTab.general.resolved(in: tabs), .general)
    }

    func testCompactTabs() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.tree = TreeDesign()
        state.treeSize = 100
        state.snowplowAuto = false
        state.snowplowRunning = false
        state.snowplowAvailable = true
        state.hesperRunning = false
        state.hesperAvailable = true
        try render(.objects, state: state, height: 640, name: "objects_legacy")
        state.hesperAuto = true
        state.objectLayer = .behind
        state.snowmanStyle = .topHat
        state.flakeMode = .subtle
        state.flakeSize = .small
        for tab in SettingsTab.allCases {
            try render(tab, state: state, height: 420, name: tab.rawValue.lowercased())
        }
        try render(.general, state: state, height: 780, name: "general_full")
        try render(.snow, state: state, width: 340, height: 420, name: "snow_narrow")
        state.flakeMode = .natural
        state.flakeSize = .medium
        try render(.snow, state: state, width: 340, height: 420, name: "snow_natural")
        try render(.objects, state: state, height: 640, name: "objects_ready")
        state.objectLayer = .moving
        try render(.objects, state: state, height: 640, name: "objects_moving")
        state.objectLayer = .front
        state.hesperRunning = true
        try render(.objects, state: state, height: 900, name: "objects_visiting")
        state.flakeMode = .rich
        state.paused = true
        state.status = "Paused"
        try render(.snow, state: state, height: 420, name: "snow_paused")

        // Resting wind footnote and per-screen pause reason in the Snow tab.
        var resting = state
        resting.paused = false
        resting.status = "Snowing"
        resting.windResting = true
        resting.screens = [
            Screen(
                key: "610-a050-0", name: "Built-in Retina Display", on: true,
                pausedReason: "Paused while an app is in full screen."
            ),
            Screen(key: "4c2d-7193-4b0e1a2f", name: "LG UltraFine", on: false),
        ]
        try render(.snow, state: resting, height: 640, name: "snow_resting")
        try render(.snow, state: resting, width: 340, height: 640, name: "snow_resting_narrow")

        resting.snowfall = true
        resting.automaticWeather = false
        try render(.snow, state: resting, height: 720, name: "snow_weather")
        resting.automaticWeather = true
        resting.status = "Automatic weather"
        try render(.snow, state: resting, height: 720, name: "snow_automatic")
        try render(.snow, state: resting, width: 340, height: 720, name: "snow_automatic_narrow")

        // Break choices, then a break under way.
        var rest = resting
        rest.breakMaxMinutes = 1440
        try render(.snow, state: rest, height: 640, name: "snow_break")
        try render(.snow, state: rest, width: 340, height: 640, name: "snow_break_narrow")
        rest.paused = true
        rest.status = "Paused for a break"
        rest.breakUntilMs = 1_797_345_000_000
        rest.pausedManually = false
        try render(.snow, state: rest, height: 640, name: "snow_break_active")

        // Objects tab snowball controls and contextual hints across states.
        var snowballs = state
        snowballs.paused = false
        snowballs.status = "Snowing"
        snowballs.hesperRunning = false
        snowballs.snowballs = Snowballs(loose: 0, snowmen: 0)
        try render(.objects, state: snowballs, height: 640, name: "objects_snowballs_none")
        snowballs.snowballs = Snowballs(loose: 2, snowmen: 0)
        try render(.objects, state: snowballs, height: 640, name: "objects_snowballs_two")
        try render(.objects, state: snowballs, width: 340, height: 640, name: "objects_snowballs_narrow")
        snowballs.snowballs = Snowballs(loose: 0, snowmen: 1)
        try render(.objects, state: snowballs, height: 640, name: "objects_snowballs_snowman")
    }

    func testRecipeSharingAndTrial() throws {
        _ = NSApplication.shared
        let line = try XCTUnwrap(ProtocolTests.examples.first {
            String(decoding: $0, as: UTF8.self).contains("\"recipe_trial\"")
        })
        let example = try Wire.decoder().decode(AgentState.self, from: line)
        var state = PictureTests.state
        state.paused = false
        state.status = "Snowing"
        state.memory = example.memory
        state.recipe = example.recipe
        try render(.objects, state: state, height: 700, name: "objects_recipe")
        try render(.objects, state: state, width: 340, height: 700, name: "objects_recipe_mistyped",
                   problem: "That isn’t a Mistle recipe code. Check it and try again.")
        state.previewing = true
        state.recipeTrial = example.recipeTrial
        try render(.objects, state: state, height: 700, name: "objects_recipe_trial")
        try render(.objects, state: state, width: 340, height: 800, name: "objects_recipe_trial_narrow")
    }

    func testLanguagePickerAndLiveTabTitles() throws {
        _ = NSApplication.shared
        try Language.$current.withValue(Language.Voice { "⟦\($0)⟧" }) {
            var state = PictureTests.state
            let languages = Language.allCases.map(\.title)
            let old = host(.general, state: state, width: 520, height: 600, scheme: .light)
            XCTAssertNil(picker(languages, in: old))

            state.language = .english
            var sent: [Command] = []
            let view = host(.general, state: state, width: 520, height: 600, scheme: .light) { sent.append($0) }
            let language = try XCTUnwrap(picker(languages, in: view))
            XCTAssertEqual(language.selectedSegment, 0)
            language.selectedSegment = 1
            XCTAssertTrue(language.sendAction(language.action, to: language.target))
            XCTAssertEqual(sent, [.setLanguage(.turkish)])
            XCTAssertEqual(Language.spoken, .english)

            let tabs = SettingsTab.available(in: state)
            Language.turkish.speak()
            view.layoutSubtreeIfNeeded()
            let translated = try XCTUnwrap(picker(tabs.map { "⟦\($0.rawValue)⟧" }, in: view))
            XCTAssertEqual(translated.selectedSegment, tabs.firstIndex(of: .general))
            XCTAssertNotNil(picker(languages, in: view))
            XCTAssertEqual(sent, [.setLanguage(.turkish)])
        }
    }

    func testFlakePickersWhilePaused() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.paused = true
        state.status = "Paused"
        let modes = ["Natural", "Subtle", "Rich"]
        let sizes = ["Small", "Medium"]
        var sent: [Command] = []
        func snow(_ width: CGFloat = 520) -> NSView {
            host(.snow, state: state, width: width, height: 560, scheme: .light) { sent.append($0) }
        }

        let legacy = snow()
        XCTAssertNil(picker(modes, in: legacy))
        XCTAssertNil(picker(sizes, in: legacy))
        state.flakeMode = .subtle
        let modeOnly = snow()
        XCTAssertNotNil(picker(modes, in: modeOnly))
        XCTAssertNil(picker(sizes, in: modeOnly))

        state.flakeSize = .medium
        state.flakeMode = nil
        XCTAssertNil(picker(sizes, in: snow()))
        for (index, mode) in FlakeMode.allCases.enumerated() {
            state.flakeMode = mode
            let view = snow(340)
            let style = try XCTUnwrap(picker(modes, in: view))
            let size = try XCTUnwrap(picker(sizes, in: view))
            for (control, titles) in [(style, modes), (size, sizes)] {
                let frame = control.convert(control.bounds, to: view)
                XCTAssertTrue(view.bounds.contains(frame))
                XCTAssertGreaterThanOrEqual(frame.width, floor(control.intrinsicContentSize.width))
                let segments = try XCTUnwrap(control.cell?.accessibilityChildren() as? [any NSAccessibilityProtocol])
                XCTAssertEqual(control.cell?.accessibilityRole(), .radioGroup)
                XCTAssertTrue(segments.allSatisfy { $0.accessibilityRole() == .radioButton })
                XCTAssertEqual(segments.compactMap { $0.accessibilityLabel() }, titles)
            }
            XCTAssertTrue(style.isEnabled)
            XCTAssertEqual(style.selectedSegment, index)
            XCTAssertEqual(size.isEnabled, mode != .natural)
            XCTAssertEqual(size.selectedSegment, 1)
            XCTAssertTrue(style.sendAction(style.action, to: style.target))
            size.sendAction(size.action, to: size.target)
            XCTAssertTrue(sent.isEmpty)
            let next = (index + 1) % modes.count
            style.selectedSegment = next
            XCTAssertTrue(style.sendAction(style.action, to: style.target))
            XCTAssertEqual(sent, [.setFlakeMode(FlakeMode.allCases[next])])
            sent.removeAll()
            size.selectedSegment = 0
            size.sendAction(size.action, to: size.target)
            XCTAssertEqual(sent, mode == .natural ? [] : [.setFlakeSize(.small)])
            sent.removeAll()
        }
    }

    func testCatCoatPickerAtCompactWidth() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.catCoat = .ginger
        try PictureTests.addCatName(to: &state)
        state.hesperRunning = false
        state.hesperAvailable = true
        let titles = CatCoat.allCases.map(\.title)
        var sent: [Command] = []
        func objects() -> NSView {
            host(.objects, state: state, width: 340, height: 900, scheme: .light) { sent.append($0) }
        }
        XCTAssertNil(picker(titles, in: objects()))
        for enabled in [false, true] {
            state.catEnabled = enabled
            let view = objects()
            let coat = try XCTUnwrap(picker(titles, in: view))
            XCTAssertTrue(view.bounds.contains(coat.convert(coat.bounds, to: view)))
            XCTAssertEqual(coat.isEnabled, enabled)
            XCTAssertEqual(coat.selectedSegment, 0)
            let segments = try XCTUnwrap(coat.cell?.accessibilityChildren() as? [any NSAccessibilityProtocol])
            XCTAssertEqual(coat.cell?.accessibilityRole(), .radioGroup)
            XCTAssertEqual(segments.compactMap { $0.accessibilityLabel() }, titles)
            coat.sendAction(coat.action, to: coat.target)
            XCTAssertTrue(sent.isEmpty)
            coat.selectedSegment = 2
            coat.sendAction(coat.action, to: coat.target)
            XCTAssertEqual(sent, enabled ? [.setCatCoat(.black)] : [])
            try render(.objects, state: state, width: 340, height: 900, name: enabled ? "cat_on" : "cat_off")
        }
        state.catName = "Çiğdem 🐈‍⬛"
        try render(.objects, state: state, width: 340, height: 900, name: "cat_named")
    }

    func testCatNameDraftLastsUntilTheAgentHasItAndCountsWholeCharacters() {
        var edit = CatNameEdit()
        let name = "Pati"
        let full = String(repeating: "👩🏾‍🚀", count: 24)
        edit.draft = "  " + full + " "
        XCTAssertEqual(edit.count, 24)
        XCTAssertEqual(edit.commit(name: name, placeholder: "Kit", limit: 24), .setCatName(full))
        XCTAssertNotNil(edit.draft)
        edit.settle(name: full, placeholder: "Kit")
        XCTAssertNil(edit.draft)
        XCTAssertNil(edit.commit(name: name, placeholder: "Kit", limit: 24))
        let oversized = "a" + String(repeating: "\u{301}", count: 2048)
        for text in [oversized, full + "a", "Pati\n", "A\u{2028}B", "a\tb", " Pati "] {
            edit.draft = text
            XCTAssertNil(edit.commit(name: name, placeholder: "Kit", limit: 24))
        }
        edit.draft = "  "
        XCTAssertEqual(edit.commit(name: name, placeholder: "Kit", limit: 24), .setCatName(""))
        edit.draft = ""
        XCTAssertNil(edit.commit(name: "Kit", placeholder: "Kit", limit: 24))
    }

    func testSnowmanPickerAtCompactWidths() throws {
        _ = NSApplication.shared
        var state = PictureTests.state
        state.objectLayer = .moving
        state.tree = TreeDesign()
        let titles = SnowmanStyle.allCases.map(\.title)
        for (width, scheme) in [(CGFloat(340), ColorScheme.dark), (520, .light)] {
            state.snowmanStyle = nil
            let legacy = host(.objects, state: state, width: width, height: 420, scheme: scheme)
            XCTAssertNil(picker(titles, in: legacy))
            XCTAssertNotNil(picker(ObjectLayer.allCases.map(\.title), in: legacy))
            for (index, style) in SnowmanStyle.allCases.enumerated() {
                state.snowmanStyle = style
                var sent: [Command] = []
                let view = host(.objects, state: state, width: width, height: 420, scheme: scheme) { sent.append($0) }
                let layer = try XCTUnwrap(picker(ObjectLayer.allCases.map(\.title), in: view))
                let snowman = try XCTUnwrap(picker(titles, in: view))
                XCTAssertEqual(snowman.selectedSegment, index)
                XCTAssertEqual(snowman.controlSize, .small)
                let frame = snowman.convert(snowman.bounds, to: view)
                XCTAssertTrue(view.bounds.contains(frame))
                XCTAssertGreaterThanOrEqual(frame.width, snowman.intrinsicContentSize.width)
                XCTAssertGreaterThan(frame.minY, layer.convert(layer.bounds, to: view).maxY)
                XCTAssertTrue(snowman.sendAction(snowman.action, to: snowman.target))
                XCTAssertTrue(sent.isEmpty)
                let next = (index + 1) % titles.count
                snowman.selectedSegment = next
                XCTAssertTrue(snowman.sendAction(snowman.action, to: snowman.target))
                XCTAssertEqual(sent, [.setSnowmanStyle(SnowmanStyle.allCases[next])])
            }
        }
    }

    func testReadingComfortAtEachEndAndWithoutIt() throws {
        var state = PictureTests.state
        var heights: [Int?: CGFloat] = [:]
        for percent in [nil, 0, 65, 100] {
            state.windowSnow = percent
            let section = VStack { WindowsSection(state: state) { _ in XCTFail("Rendering sent a command") } }
                .padding(16).frame(width: 340).homeStyle()
            let name = "reading_comfort_\(percent.map(String.init) ?? "older")"
            for scheme in [ColorScheme.light, .dark] {
                heights[percent] = try PictureTests().draw(section, "\(name)_\(scheme)", scheme: scheme).height
            }
        }
        let older = try XCTUnwrap(heights[nil])
        for percent in [0, 65, 100] { XCTAssertGreaterThan(try XCTUnwrap(heights[percent]), older + 80) }
    }

    private func host(_ tab: SettingsTab, state: AgentState, width: CGFloat, height: CGFloat, scheme: ColorScheme,
                      problem: String? = nil,
                      send: @escaping (Command) -> Void = { _ in XCTFail("Rendering sent a command") }) -> NSView {
        let view = SettingsTabs(
            state: state, problem: problem ?? (tab == .general ? "Could not save settings." : nil),
            selection: .constant(tab), send: send, openTour: { XCTFail("Rendering opened the tour") }
        )
        .frame(width: width, height: height)
        .background(Color(nsColor: .windowBackgroundColor))
        .environment(\.colorScheme, scheme)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        host.frame = CGRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(host.bounds.size, CGSize(width: width, height: height))
        return host
    }

    private func render(_ tab: SettingsTab, state: AgentState, width: CGFloat = 520, height: CGFloat, name: String,
                        problem: String? = nil) throws {
        try FileManager.default.createDirectory(at: PictureTests.stills, withIntermediateDirectories: true)
        for scheme in [ColorScheme.light, .dark] {
            let host = host(tab, state: state, width: width, height: height, scheme: scheme, problem: problem)
            let expected = tab == .objects ? state.objectLayer : nil
            let layer = picker(ObjectLayer.allCases.map(\.title), in: host)
            XCTAssertEqual(layer?.selectedSegment, expected.flatMap { ObjectLayer.allCases.firstIndex(of: $0) })
            let style = tab == .objects ? state.snowmanStyle : nil
            let snowman = picker(SnowmanStyle.allCases.map(\.title), in: host)
            XCTAssertEqual(snowman?.selectedSegment, style.flatMap { SnowmanStyle.allCases.firstIndex(of: $0) })
            let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: rep)
            let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
            let file = "home_tabs_\(name)_\(scheme == .light ? "light" : "dark").png"
            try png.write(to: PictureTests.stills.appendingPathComponent(file))
        }
    }

    private func picker(_ titles: [String], in view: NSView) -> NSSegmentedControl? {
        if let picker = view as? NSSegmentedControl,
           (0..<picker.segmentCount).compactMap({ picker.label(forSegment: $0) }) == titles {
            return picker
        }
        for child in view.subviews {
            if let picker = picker(titles, in: child) { return picker }
        }
        return nil
    }

    private func snapshot(
        _ tab: SettingsTab, state: AgentState, width: CGFloat = 520, height: CGFloat, scheme: ColorScheme = .light
    ) throws -> Data {
        let view = host(tab, state: state, width: width, height: height, scheme: scheme)
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        return try XCTUnwrap(rep.representation(using: .png, properties: [:]))
    }
}
