import Foundation
import XCTest

@testable import HomeCore

final class ProtocolTests: XCTestCase {
    /// The example lines the agent tests against too.
    static let examples: [Data] = {
        let file = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("../../crates/effects-core/protocol.jsonl").standardized
        let text = try! String(contentsOf: file, encoding: .utf8)
        return text.split(separator: "\n")
            .filter { !$0.hasPrefix("//") && !$0.trimmingCharacters(in: .whitespaces).isEmpty }
            .map { Data($0.utf8) }
    }()

    func json(_ data: Data) throws -> NSDictionary {
        try JSONSerialization.jsonObject(with: data) as! NSDictionary
    }

    private func stateExample() throws -> Data {
        try XCTUnwrap(Self.examples.first { try json($0)["type"] as? String == "state" })
    }

    func testEveryExampleReadsAndWritesBackTheSame() throws {
        var kinds: Set<String> = []
        for line in Self.examples {
            let value = try json(line)
            let kind = value["type"] as! String
            kinds.insert(kind)
            let back: Data
            if kind == "state" || kind == "error" {
                back = try Wire.encoder().encode(try Wire.decoder().decode(Message.self, from: line))
            } else {
                back = try Wire.encoder().encode(try Wire.decoder().decode(Command.self, from: line))
            }
            XCTAssertEqual(try json(back), value, String(decoding: line, as: UTF8.self))
        }
        XCTAssertEqual(kinds.count, 59, "one or more examples of each kind")
    }

    func testLongRecipePastesStayWithinOneLineAndNeverTruncateToAValidCode() {
        let code = "MIST7MZV0VZN0JNDS5CS"
        let paste = "MIST" + String(repeating: " -", count: 40_000) + code.dropFirst(4)
        let compact = RecipeSection.previewCode(paste)
        XCTAssertLessThan(Wire.line(.previewRecipe(compact)).count, 64 * 1024)
        XCTAssertTrue(compact == code)
        let tooLong = RecipeSection.previewCode(paste + String(repeating: "X", count: 70_000))
        XCTAssertGreaterThan(tooLong.count, code.count)
        XCTAssertLessThan(Wire.line(.previewRecipe(tooLong)).count, 64 * 1024)
    }

    func testUpdatesAreOptionalInV3() throws {
        let state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        XCTAssertEqual(state.updates, Updates(automatic: true, canCheck: true,
                                              lastCheckMs: 1_797_345_000_000, availableVersion: "1.2.0"))
        let old = try XCTUnwrap(Self.examples.first { try json($0)["break_until_ms"] != nil })
        XCTAssertNil(try Wire.decoder().decode(AgentState.self, from: old).updates)
    }

    func testMaintenanceCommandsAndRestoreRecords() throws {
        XCTAssertEqual(try json(Wire.line(.resetEffects)), ["type": "reset_effects"])
        XCTAssertEqual(try json(Wire.line(.quit)), ["type": "quit"])
        let state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        XCTAssertEqual(state.wallpaperRestoreKeys, ["4c2d-7193-4b0e1a2f", "offline"])
        XCTAssertEqual(state.applied, .setWallpaper(false))
        let old = try XCTUnwrap(Self.examples.first { try json($0)["break_until_ms"] != nil })
        let legacy = try Wire.decoder().decode(AgentState.self, from: old)
        XCTAssertNil(legacy.wallpaperRestoreKeys)
        XCTAssertNil(legacy.applied)
    }

    func testOptionalSnowballScreenKeys() throws {
        for key in [nil, "610-a050-0"] {
            let actions: [(String, Command)] = [
                ("make_snowball", .makeSnowball(screen: key)),
                ("stack_snowballs", .stackSnowballs(screen: key)),
                ("separate_snowman", .separateSnowman(screen: key)),
                ("remove_snowballs", .removeSnowballs(all: false, screen: key)),
            ]
            for (type, command) in actions {
                var expected = ["type": type]
                expected["screen"] = key
                let line = Wire.line(command)
                XCTAssertEqual(try json(line), expected as NSDictionary)
                XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), command)
            }
        }
        let state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        XCTAssertEqual(state.screens.map(\.snowballs), [
            Snowballs(loose: 1, snowmen: 0), Snowballs(loose: 0, snowmen: 1),
        ])
        let old = try XCTUnwrap(Self.examples.first { try json($0)["break_until_ms"] != nil })
        XCTAssertNil(try Wire.decoder().decode(AgentState.self, from: old).screens.first?.snowballs)
        let bad = Data(#"{"key":"a","name":"Display","on":true,"snowballs":{"loose":1,"snowmen":9223372036854775807}}"#.utf8)
        XCTAssertNil(try Wire.decoder().decode(Screen.self, from: bad).snowballs)
    }

    func testBreakCommandsAndOptionalV3Fields() throws {
        XCTAssertEqual(try json(Wire.line(.startBreak(minutes: 17))), ["type": "start_break", "minutes": 17])
        XCTAssertEqual(try json(Wire.line(.endBreak)), ["type": "end_break"])
        let missing = Data(#"{"type":"start_break"}"#.utf8)
        XCTAssertThrowsError(try Wire.decoder().decode(Command.self, from: missing))

        let active = try XCTUnwrap(Self.examples.first { try json($0)["break_until_ms"] != nil })
        let state = try Wire.decoder().decode(AgentState.self, from: active)
        XCTAssertNil(state.undoSnowballs)
        XCTAssertNil(state.restoredSnowballs)
        XCTAssertNil(state.crashReportMs)
        XCTAssertTrue(state.paused)
        XCTAssertEqual(state.pausedManually, false)
        XCTAssertEqual(state.breakUntilMs, 1_797_345_000_000)
        XCTAssertEqual(state.breakMaxMinutes, 1440)
        let controls = try XCTUnwrap(BreakControls(state))
        XCTAssertEqual(controls.status(in: .gmt), "Effects resume at 14:30")
        XCTAssertNil(controls.start("10"))

        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields.removeValue(forKey: "break_max_minutes")
        let data = try JSONSerialization.data(withJSONObject: fields)
        let legacy = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertNil(BreakControls(legacy))
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
    }

    func testPartialUndoAndCrashReport() throws {
        let line = try XCTUnwrap(Self.examples.first { try json($0)["undo_snowballs"] != nil })
        let state = try Wire.decoder().decode(AgentState.self, from: line)
        XCTAssertEqual(state.undoSnowballs, Snowballs(loose: 2, snowmen: 1))
        XCTAssertEqual(state.screens.last?.undoSnowballs, state.undoSnowballs)
        XCTAssertEqual(state.restoredSnowballs, Snowballs(loose: 1, snowmen: 0))
        XCTAssertEqual(state.crashReportMs, 1_797_345_000_000)
        XCTAssertNil(state.screens.first?.undoSnowballs)
        XCTAssertEqual(SnowballUndo(state)?.canRestore, false)
    }

    func testARecipeOnTrialIsAPreview() throws {
        let line = try XCTUnwrap(Self.examples.first { try json($0)["recipe_trial"] != nil })
        let state = try Wire.decoder().decode(AgentState.self, from: line)
        XCTAssertTrue(state.previewing)
        let recipe = try XCTUnwrap(state.recipeTrial).recipe
        XCTAssertEqual(recipe.scene, "lantern-bridge")
        XCTAssertEqual(recipe.tree.ornaments.first, 12)
        XCTAssertEqual(recipe.snowmanStyle, .beanie)
        XCTAssertFalse(recipe.windResting)
    }

    func testTheExampleStateIsThisVersion() throws {
        let line = try stateExample()
        guard case .state(let state) = try Wire.decoder().decode(Message.self, from: line) else {
            return XCTFail("a state")
        }
        XCTAssertEqual(state.version, protocolVersion)
        XCTAssertEqual(state.frameRates, [15, 20, 30, 60])
        XCTAssertEqual(state.flakeMode, .subtle)
        XCTAssertEqual(state.flakeSize, .small)
        XCTAssertEqual(state.snowfall, true)
        XCTAssertEqual(state.automaticWeather, false)
        XCTAssertEqual(state.fps, 30)
        XCTAssertEqual(state.dockSupport, .estimated)
        XCTAssertEqual(state.screens.map(\.on), [true, false])
        XCTAssertEqual(state.launchAtLogin, false)
        XCTAssertEqual(state.launchAtLoginAvailable, true)
        XCTAssertEqual(state.powerSaving, false)
        XCTAssertEqual(state.launchAtLoginRequiresApproval, true)
        XCTAssertEqual(state.windHeld, false)
        XCTAssertEqual(state.recipe, "MIST-5J42-FP43-GRN1-22HN")
        XCTAssertNil(state.recipeTrial)
        XCTAssertEqual(state.snowman, [18.5, 12.25, 8.0])

        var legacy = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        XCTAssertNotNil(state.tree)
        XCTAssertEqual(state.hesperAuto, true)
        XCTAssertEqual(state.hesperRunning, false)
        XCTAssertEqual(state.hesperAvailable, true)
        XCTAssertEqual(state.treeGifts, TreeGifts())
        XCTAssertEqual(state.treeSize, 100)
        XCTAssertEqual(state.objectLayer, .behind)
        XCTAssertEqual(state.snowmanStyle, .topHat)
        legacy.removeValue(forKey: "tree_gifts")
        legacy.removeValue(forKey: "tree_size")
        let older = try Wire.decoder().decode(AgentState.self, from: JSONSerialization.data(withJSONObject: legacy))
        XCTAssertNil(older.treeGifts)
        XCTAssertNil(older.treeSize)
        XCTAssertEqual(older.tree, state.tree)
        legacy.removeValue(forKey: "tree")
        legacy.removeValue(forKey: "launch_at_login_requires_approval")
        legacy.removeValue(forKey: "wind_held")
        let data = try JSONSerialization.data(withJSONObject: legacy)
        guard case .state(let old) = try Wire.decoder().decode(Message.self, from: data) else {
            return XCTFail("expected a legacy v3 state")
        }
        XCTAssertNil(old.launchAtLoginRequiresApproval)
        XCTAssertNil(old.windHeld)
        XCTAssertNil(old.tree)
    }

    func testFlakeCommands() throws {
        for (mode, token) in [(FlakeMode.natural, "natural"), (.subtle, "subtle"), (.rich, "rich")] {
            let line = Wire.line(.setFlakeMode(mode))
            XCTAssertEqual(try json(line), ["type": "set_flake_mode", "mode": token])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setFlakeMode(mode))
        }
        for (size, token) in [(FlakeSize.small, "small"), (.medium, "medium")] {
            let line = Wire.line(.setFlakeSize(size))
            XCTAssertEqual(try json(line), ["type": "set_flake_size", "size": token])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setFlakeSize(size))
        }
        for bad in [#"{"type":"set_flake_mode","mode":"Rich"}"#, #"{"type":"set_flake_size","size":1}"#] {
            XCTAssertThrowsError(try Wire.decoder().decode(Command.self, from: Data(bad.utf8)))
        }
    }

    func testLegacyAndMalformedFlakeSettingsDoNotDiscardOtherState() throws {
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields.removeValue(forKey: "flake_mode")
        fields.removeValue(forKey: "flake_size")
        let data = try JSONSerialization.data(withJSONObject: fields)
        let legacy = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertNil(legacy.flakeMode)
        XCTAssertNil(legacy.flakeSize)
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))

        func check(_ mode: Any, _ size: Any, expectedMode: FlakeMode?, expectedSize: FlakeSize?) throws {
            fields["flake_mode"] = mode
            fields["flake_size"] = size
            var expected = legacy
            expected.flakeMode = expectedMode
            expected.flakeSize = expectedSize
            let line = try JSONSerialization.data(withJSONObject: fields)
            XCTAssertEqual(try Wire.decoder().decode(Message.self, from: line), .state(expected))
        }
        try check("natural", "medium", expectedMode: .natural, expectedSize: .medium)
        for invalid: Any in ["future", NSNull(), 42, ["bad"]] {
            try check(invalid, "small", expectedMode: nil, expectedSize: .small)
            try check("rich", invalid, expectedMode: .rich, expectedSize: nil)
        }
    }

    func testObjectLayerCommandsAndLegacyState() throws {
        XCTAssertEqual(ObjectLayer.allCases.map(\.title), ["Behind", "While Moving", "In Front"])
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        for (choice, token) in [(ObjectLayer.behind, "behind"), (.moving, "moving"), (.front, "front")] {
            let line = Wire.line(.setObjectLayer(choice))
            XCTAssertEqual(try json(line), ["type": "set_object_layer", "layer": token])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setObjectLayer(choice))
            fields["object_layer"] = token
            let data = try JSONSerialization.data(withJSONObject: fields)
            let state = try Wire.decoder().decode(AgentState.self, from: data)
            XCTAssertEqual(state.objectLayer, choice)
            XCTAssertEqual(try json(Wire.encoder().encode(Message.state(state))), try json(data))
        }
        fields.removeValue(forKey: "object_layer")
        let data = try JSONSerialization.data(withJSONObject: fields)
        guard case .state(let legacy) = try Wire.decoder().decode(Message.self, from: data) else {
            return XCTFail("expected a legacy v3 state")
        }
        XCTAssertNil(legacy.objectLayer)
        XCTAssertNotNil(legacy.tree)
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
    }

    func testExtremePercentagesDoNotReachTheControls() throws {
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields["tree_size"] = Int.min
        fields["window_snow"] = Int.max
        fields["snowballs"] = ["loose": 1, "snowmen": Int.max]
        let data = try JSONSerialization.data(withJSONObject: fields)
        guard case .state(let state) = try Wire.decoder().decode(Message.self, from: data) else {
            return XCTFail("a state")
        }
        XCTAssertNil(state.treeSize)
        XCTAssertNil(state.windowSnow)
        XCTAssertNil(state.snowballs)
        XCTAssertEqual(state.fps, 30)
    }

    func testWindowSnowCommandsAndLegacyState() throws {
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        for percent in [100, 30, 0, nil] {
            fields["window_snow"] = percent
            let data = try JSONSerialization.data(withJSONObject: fields)
            let state = try Wire.decoder().decode(AgentState.self, from: data)
            XCTAssertEqual(state.windowSnow, percent)
            XCTAssertEqual(try json(Wire.encoder().encode(Message.state(state))), try json(data))
            guard let percent else { continue }
            let line = Wire.line(.setWindowSnow(percent))
            XCTAssertEqual(try json(line), ["type": "set_window_snow", "percent": percent])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setWindowSnow(percent))
        }
    }

    func testReadingComfortSendsEachStepOnceWhileItMoves() {
        var edit = WindowSnowEdit()
        var sent: [Command] = []
        // The agent is still answering the first step when the last one goes out.
        func move(_ position: Double, saved: Int = 30) {
            if let command = edit.move(to: position, saved: saved) { sent.append(command) }
        }
        edit.editingChanged(true, saved: 30)
        for position in [30, 32.4, 32.6, 34, 37.4, 37.5, 41] { move(position) }
        XCTAssertEqual(sent, [.setWindowSnow(35), .setWindowSnow(40)])
        XCTAssertEqual(edit.position, 41)
        for late in [30, 35, 40] { XCTAssertEqual(edit.percent(saved: late), 40) }
        edit.settle()
        XCTAssertEqual(edit.position, 41, "A knob that is held still stays under the pointer")
        edit.editingChanged(false, saved: 35)
        XCTAssertEqual(edit.position, 40)
        edit.settle()
        XCTAssertEqual(edit, WindowSnowEdit())
        XCTAssertEqual(edit.percent(saved: 65), 65)

        // Keyboard and VoiceOver steps arrive outside a drag.
        sent = []
        for position in [45.0, 50, 45, 45, 0] { move(position, saved: 40) }
        XCTAssertEqual(sent, [45, 50, 45, 0].map(Command.setWindowSnow))
    }

    func testSnowmanStylesAndLegacyState() throws {
        XCTAssertEqual(SnowmanStyle.allCases.map(\.title), ["Plain", "Top Hat", "Beanie"])
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        for (style, token) in [(SnowmanStyle.plain, "plain"), (.topHat, "top_hat"), (.beanie, "beanie")] {
            let line = Wire.line(.setSnowmanStyle(style))
            XCTAssertEqual(try json(line), ["type": "set_snowman_style", "style": token])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setSnowmanStyle(style))
            fields["snowman_style"] = token
            let data = try JSONSerialization.data(withJSONObject: fields)
            let state = try Wire.decoder().decode(AgentState.self, from: data)
            XCTAssertEqual(state.snowmanStyle, style)
            XCTAssertEqual(try json(Wire.encoder().encode(Message.state(state))), try json(data))
        }
        fields.removeValue(forKey: "snowman_style")
        let data = try JSONSerialization.data(withJSONObject: fields)
        guard case .state(let legacy) = try Wire.decoder().decode(Message.self, from: data) else {
            return XCTFail("expected a legacy v3 state")
        }
        XCTAssertNil(legacy.snowmanStyle)
        XCTAssertEqual(legacy.objectLayer, .behind)
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
    }

    func testCatCommandsAndOptionalState() throws {
        let state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        XCTAssertEqual(state.catEnabled, false)
        XCTAssertEqual(state.cozyBox, false)
        XCTAssertEqual(state.catPurr, false)
        XCTAssertEqual(state.catCoat, .ginger)
        XCTAssertEqual(state.catSize, 100)
        XCTAssertEqual(try json(Wire.line(.setCatSize(150))), ["type": "set_cat_size", "percent": 150])
        XCTAssertEqual(state.catName, state.catDefaultName)
        XCTAssertEqual(state.catNameLimit, 24)
        for name in ["Çiğdem 🐈‍⬛", ""] {
            let line = Wire.line(.setCatName(name))
            XCTAssertEqual(try json(line), ["type": "set_cat_name", "name": name])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setCatName(name))
        }
        let old = try XCTUnwrap(Self.examples.first { try json($0)["break_until_ms"] != nil })
        let legacy = try Wire.decoder().decode(AgentState.self, from: old)
        XCTAssertNil(legacy.catEnabled)
        XCTAssertNil(legacy.cozyBox)
        XCTAssertNil(legacy.catPurr)
        XCTAssertNil(legacy.catCoat)
        XCTAssertNil(legacy.catSize)
        XCTAssertNil(legacy.catName)
        XCTAssertNil(legacy.catDefaultName)
        XCTAssertNil(legacy.catNameLimit)
        for enabled in [true, false] {
            let box = Wire.line(.setCozyBox(enabled))
            XCTAssertEqual(try json(box), ["type": "set_cozy_box", "on": enabled])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: box), .setCozyBox(enabled))
            let purr = Wire.line(.setCatPurr(enabled))
            XCTAssertEqual(try json(purr), ["type": "set_cat_purr", "on": enabled])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: purr), .setCatPurr(enabled))
            let line = Wire.line(.setCatEnabled(enabled))
            XCTAssertEqual(try json(line), ["type": "set_cat_enabled", "enabled": enabled])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setCatEnabled(enabled))
        }
        XCTAssertEqual(CatCoat.allCases.map(\.title), ["Ginger", "Gray", "Black", "White"])
        for coat in CatCoat.allCases {
            let line = Wire.line(.setCatCoat(coat))
            XCTAssertEqual(try json(line), ["type": "set_cat_coat", "coat": coat.rawValue])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setCatCoat(coat))
        }
        for bad in [#"{"type":"set_cat_purr","on":1}"#, #"{"type":"set_cozy_box","on":1}"#, #"{"type":"set_cat_name","name":1}"#, #"{"type":"set_cat_enabled","enabled":1}"#, #"{"type":"set_cat_coat","coat":"gray"}"#] {
            XCTAssertThrowsError(try Wire.decoder().decode(Command.self, from: Data(bad.utf8)))
        }
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields["cat_coat"] = "unknown"
        let data = try JSONSerialization.data(withJSONObject: fields)
        let future = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertNil(future.catCoat)
        XCTAssertEqual(future.tree, state.tree)
    }

    func testHesperCommandAndLegacyState() throws {
        let line = Wire.line(.inviteHesper)
        XCTAssertEqual(try json(line), ["type": "invite_hesper"])
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .inviteHesper)
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        XCTAssertEqual(try json(Wire.line(.endHesperVisit)), ["type": "end_hesper_visit"])
        for enabled in [false, true] {
            let line = Wire.line(.setHesperAuto(enabled))
            XCTAssertEqual(try json(line), ["type": "set_hesper_auto", "enabled": enabled])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setHesperAuto(enabled))
        }
        fields["hesper_running"] = true
        fields["hesper_available"] = false
        let state = try Wire.decoder().decode(AgentState.self, from: JSONSerialization.data(withJSONObject: fields))
        XCTAssertEqual(state.hesperRunning, true)
        XCTAssertEqual(state.hesperAvailable, false)
        XCTAssertTrue(try XCTUnwrap(VisitorControls(state)).canEnd)
        fields.removeValue(forKey: "hesper_auto")
        let invitedOnly = try Wire.decoder().decode(AgentState.self, from: JSONSerialization.data(withJSONObject: fields))
        let controls = try XCTUnwrap(VisitorControls(invitedOnly))
        XCTAssertNil(controls.automatic)
        XCTAssertFalse(controls.canEnd)
        fields.removeValue(forKey: "hesper_running")
        fields.removeValue(forKey: "hesper_available")
        let data = try JSONSerialization.data(withJSONObject: fields)
        let legacy = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertNil(VisitorControls(legacy))
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
    }

    func testSnowplowCommandsAndLegacyState() throws {
        XCTAssertEqual(try json(Wire.line(.runSnowplow)), ["type": "run_snowplow"])
        for on in [false, true] {
            let line = Wire.line(.setSnowplowAuto(on))
            XCTAssertEqual(try json(line), ["type": "set_snowplow_auto", "on": on])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setSnowplowAuto(on))
        }
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields.removeValue(forKey: "snowplow_auto")
        fields.removeValue(forKey: "snowplow_running")
        fields.removeValue(forKey: "snowplow_available")
        let data = try JSONSerialization.data(withJSONObject: fields)
        let legacy = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertNil(legacy.snowplowAuto)
        XCTAssertNil(legacy.snowplowRunning)
        XCTAssertNil(SnowplowControls(legacy))
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
    }

    func testSnowplowAccessibilityHintsAndAvailability() throws {
        var state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        let idle = try XCTUnwrap(SnowplowControls(state))
        XCTAssertFalse(idle.automatic)
        XCTAssertNil(idle.status)
        XCTAssertTrue(idle.runHint.contains("enabled screen"))

        state.snowplowAvailable = false
        XCTAssertEqual(SnowplowControls(state)?.status, "Waiting for snow on an active display.")
        state.snowplowAvailable = true
        state.snowplowRunning = true
        let running = try XCTUnwrap(SnowplowControls(state))
        XCTAssertEqual(running.status, "Running…")
        XCTAssertEqual(running.runHint, running.status)

        state.snowplowRunning = false
        state.paused = true
        state.snowplowAuto = true
        let paused = try XCTUnwrap(SnowplowControls(state))
        XCTAssertTrue(paused.automatic)
        XCTAssertEqual(paused.status, "Resume effects to run the snowplow.")
        XCTAssertEqual(paused.runHint, paused.status)

        state.snowplowRunning = nil
        XCTAssertNil(SnowplowControls(state))
        state.snowplowRunning = false
        state.snowplowAuto = nil
        XCTAssertNil(SnowplowControls(state))
    }

    func testTreeSizeAndPositionCommands() throws {
        XCTAssertEqual(try json(Wire.line(.setTreeSize(120))), ["type": "set_tree_size", "percent": 120])
        XCTAssertEqual(try json(Wire.line(.resetTreePositions)), ["type": "reset_tree_positions"])
    }

    func testFullSizeIsInTheMiddleOfTheSlider() {
        for sizes in [60...150, 80...200] {
            let scale = SizeScale(sizes: sizes)
            XCTAssertEqual(scale.place(of: 100), 0)
            XCTAssertEqual(scale.place(of: sizes.lowerBound), -1)
            XCTAssertEqual(scale.place(of: sizes.upperBound), 1)
            for percent in stride(from: sizes.lowerBound, through: sizes.upperBound, by: 5) {
                XCTAssertEqual(scale.percent(at: scale.place(of: percent)), percent)
            }
        }
        XCTAssertEqual(SizeScale(sizes: 80...200).place(of: 150), 0.5)
    }

    func testSizeCommitsOnceOnRelease() {
        let scale = SizeScale(sizes: 60...150)
        var edit = SizeEdit()
        XCTAssertNil(edit.editingChanged(true, on: scale, saved: 100))
        for place in stride(from: -1, through: 1, by: 0.01) {
            XCTAssertNil(edit.set(place, on: scale, saved: 100))
            XCTAssertEqual(edit.draft, place)
        }
        XCTAssertEqual(edit.editingChanged(false, on: scale, saved: 100), 150)
        XCTAssertNil(edit.draft)
        XCTAssertNil(edit.editingChanged(false, on: scale, saved: 100))
        XCTAssertNil(edit.editingChanged(true, on: scale, saved: 150))
        XCTAssertNil(edit.set(0, on: scale, saved: 150))
        XCTAssertNil(edit.set(1, on: scale, saved: 150))
        XCTAssertNil(edit.editingChanged(false, on: scale, saved: 150))
    }

    func testKeysMoveTheSizeByOneStep() {
        // They need no drag callbacks.
        let scale = SizeScale(sizes: 80...200)
        var edit = SizeEdit()
        XCTAssertEqual(edit.set(0.01, on: scale, saved: 100), 105)
        XCTAssertEqual(edit.set(-0.01, on: scale, saved: 100), 95)
        var size = 100
        while let next = edit.set(scale.place(of: size) + 0.1, on: scale, saved: size) {
            XCTAssertEqual(next, size + 5)
            size = next
        }
        XCTAssertEqual(size, 200)
        XCTAssertNil(edit.set(0, on: scale, saved: 100))
        XCTAssertNil(edit.set(1, on: scale, saved: 200))
        XCTAssertNil(edit.set(-1, on: scale, saved: 80))
        XCTAssertNil(edit.draft)
    }

    func testTreeDraftAndWire() throws {
        let original = TreeDesign()
        var draft = original
        draft.place(1, at: 0)
        draft.place(7, at: 2)
        draft.place(3, at: 12)
        XCTAssertFalse(draft.enabled)
        XCTAssertEqual(original.ornaments, Array(repeating: 0, count: 13))
        draft.enabled = true
        for lights in TreeDesign.Lights.allCases {
            draft.lights = lights
            let line = Wire.line(.setTree(draft))
            XCTAssertEqual(try json(line), ["type": "set_tree", "tree": [
                "enabled": true, "snow": true, "star": true, "lights": lights.rawValue, "light_mode": "twinkle",
                "ornaments": [1, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3]]])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setTree(draft))
        }
        draft.place(0, at: 2)
        XCTAssertEqual(draft.ornaments[2], 0)
        draft.clear()
        XCTAssertEqual(draft.ornaments, original.ornaments)
        XCTAssertTrue(draft.enabled)
        XCTAssertEqual(draft.lights, .color)
    }

    func testLightModesTravelWithTheTreeAndOlderDesignsTwinkle() throws {
        var tree = TreeDesign()
        XCTAssertEqual(tree.lightMode, .twinkle)
        for mode in TreeDesign.LightMode.allCases {
            tree.lightMode = mode
            let line = Wire.line(.setTree(tree))
            let sent = try XCTUnwrap(try JSONSerialization.jsonObject(with: line) as? [String: Any])
            XCTAssertEqual((sent["tree"] as? [String: Any])?["light_mode"] as? String, mode.rawValue)
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), .setTree(tree))
        }
        let older = Data(#"{"enabled":true,"snow":true,"star":true,"lights":"color","ornaments":[0,0,0,0,0,0,0,0,0,0,0,0,0]}"#.utf8)
        XCTAssertEqual(try Wire.decoder().decode(TreeDesign.self, from: older).lightMode, .twinkle)
    }

    func testOrnamentLayoutsRetainUnsavedEditsWithoutChangingOtherSettings() throws {
        var tree = TreeDesign()
        tree.enabled = true
        tree.snow = false
        tree.place(8, at: 3)
        let mine = tree
        var layouts = TreeDesign.Layouts()
        var seen = Set<[Int]>()
        for choice in TreeDesign.Arrangement.allCases {
            layouts.select(choice, in: &tree)
            XCTAssertTrue(seen.insert(tree.ornaments).inserted)
            XCTAssertEqual(tree.ornaments.count, 13)
            XCTAssertTrue(tree.ornaments.allSatisfy { (0...12).contains($0) })
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Wire.line(.setTree(tree))), .setTree(tree))
        }
        tree.place(9, at: 0)
        tree.lights = .color
        tree.star = false
        let edited = tree
        layouts.select(.mine, in: &tree)
        XCTAssertEqual(tree.ornaments, mine.ornaments)
        XCTAssertEqual(tree.lights, .color)
        XCTAssertFalse(tree.star)
        XCTAssertTrue(tree.enabled)
        XCTAssertFalse(tree.snow)
        layouts.select(.candlelight, in: &tree)
        XCTAssertEqual(tree, edited)
    }

    func testRejectsInvalidTreeSlots() throws {
        var fields = try JSONSerialization.jsonObject(with: Wire.encoder().encode(TreeDesign())) as! [String: Any]
        for ids in [[0], Array(repeating: 0, count: 14), Array(repeating: 13, count: 13),
                    Array(repeating: -1, count: 13)] {
            fields["ornaments"] = ids
            let data = try JSONSerialization.data(withJSONObject: fields)
            XCTAssertThrowsError(try Wire.decoder().decode(TreeDesign.self, from: data))
        }
    }

    func testWallpaperCommandsAndOptionalV3Fields() throws {
        let scene = Command.setWallpaperScene("aurora-fjord")
        XCTAssertEqual(try json(Wire.line(scene)), ["type": "set_wallpaper_scene", "scene": "aurora-fjord"])
        XCTAssertEqual(try Wire.decoder().decode(Command.self, from: Wire.line(scene)), scene)
        XCTAssertEqual(try json(Wire.line(.setWallpaper(false))), ["type": "set_wallpaper", "on": false])

        let line = try stateExample()
        var fields = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        for key in ["wallpaper_scene", "wallpaper_scenes", "wallpaper_blocker", "wallpaper_changing",
                    "wallpaper_motion", "wallpaper_motion_scenes", "wallpaper_motion_level", "wallpaper_motion_details"] {
            fields.removeValue(forKey: key)
        }
        let legacy = try JSONSerialization.data(withJSONObject: fields)
        var state = try Wire.decoder().decode(AgentState.self, from: legacy)
        XCTAssertNil(state.wallpaperScene)
        XCTAssertNil(state.wallpaperScenes)
        XCTAssertNil(state.wallpaperBlocker)
        XCTAssertNil(state.wallpaperChanging)
        XCTAssertNil(state.wallpaperMotion)
        XCTAssertNil(state.wallpaperMotionScenes)
        XCTAssertNil(state.wallpaperMotionLevel)
        XCTAssertNil(state.wallpaperMotionDetails)
        XCTAssertNil(state.selectScene(.auroraFjord))

        fields["wallpaper_scenes"] = ["aurora-fjord", "pine-valley", "unknown"]
        fields["wallpaper_scene"] = "pine-valley"
        fields["wallpaper_blocker"] = "Unavailable on this desktop."
        fields["wallpaper"] = false
        let data = try JSONSerialization.data(withJSONObject: fields)
        state = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(state))), try json(data))
        XCTAssertEqual(state.winterScenes, [.pineValley, .auroraFjord])
        XCTAssertFalse(state.canToggleWallpaper)
        XCTAssertEqual(state.selectScene(.auroraFjord), scene)
        XCTAssertNil(state.selectScene(.lanternBridge))
        state.wallpaper = true
        state.wallpaperAvailable = false
        XCTAssertTrue(state.canToggleWallpaper)
        XCTAssertNil(state.selectScene(.auroraFjord))
        state.wallpaperBlocker = nil
        state.wallpaperAvailable = true
        XCTAssertEqual(state.selectScene(.auroraFjord), scene)
    }

    func testLegacyMotionSupportsOnlyAuroraFjord() throws {
        let line = try stateExample()
        var fields = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        fields.removeValue(forKey: "wallpaper_motion_scenes")
        var state = try Wire.decoder().decode(AgentState.self, from: JSONSerialization.data(withJSONObject: fields))
        XCTAssertNil(state.wallpaperMotionScenes)
        XCTAssertFalse(state.wallpaper)
        XCTAssertEqual(state.sceneMotion, true)
        state.wallpaperBlocker = "Unavailable on this desktop."
        state.wallpaperMotion = false
        XCTAssertEqual(state.sceneMotion, false)
        XCTAssertEqual(try json(Wire.line(.setWallpaperMotion(false))), ["type": "set_wallpaper_motion", "on": false])
        state.wallpaper = true
        XCTAssertEqual(state.sceneMotion, false)
        state.wallpaperMotion = nil
        XCTAssertNil(state.sceneMotion)
        state.wallpaperMotion = true
        for scene in WinterScene.allCases where scene != .auroraFjord {
            state.wallpaperScene = scene.id
            XCTAssertNil(state.sceneMotion)
            XCTAssertNil(state.selectMotionLevel(.gentle))
        }
        state.wallpaperScene = "aurora-fjord"
        state.wallpaperScenes = ["pine-valley"]
        XCTAssertNil(state.sceneMotion)
    }

    func testMotionRequiresBothGalleryAndAdvertisedSupport() throws {
        let line = try stateExample()
        var fields = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        fields["wallpaper_scenes"] = ["aurora-fjord", "pine-valley", "future"]
        for supported in [["pine-valley", "lantern-bridge", "future"], []] {
            fields["wallpaper_motion_scenes"] = supported
            let data = try JSONSerialization.data(withJSONObject: fields)
            var state = try Wire.decoder().decode(AgentState.self, from: data)
            XCTAssertEqual(state.wallpaperMotionScenes, supported)
            XCTAssertEqual(try json(Wire.encoder().encode(Message.state(state))), try json(data))
            XCTAssertNil(state.sceneMotion(for: .auroraFjord))
            XCTAssertNil(state.sceneMotion(for: .lanternBridge))
            XCTAssertEqual(state.sceneMotion(for: .pineValley), supported.isEmpty ? nil : true)
            state.wallpaperScene = "future"
            XCTAssertNil(state.sceneMotion)
            XCTAssertNil(state.selectMotionLevel(.vivid))
            state.wallpaperMotion = nil
            XCTAssertNil(state.sceneMotion(for: .pineValley))
        }
    }

    func testMotionLevelWireFormat() throws {
        XCTAssertEqual(MotionLevel.allCases.map(\.title), ["Gentle", "Natural", "Vivid"])
        for level in MotionLevel.allCases {
            let command = Command.setWallpaperMotionLevel(level)
            let line = Wire.line(command)
            XCTAssertEqual(try json(line), ["type": "set_wallpaper_motion_level", "level": level.rawValue])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), command)
        }
    }

    func testMotionDetailsWireFormatAndLegacyLevels() throws {
        for on in [false, true] {
            let command = Command.setWallpaperMotionDetails(on)
            let line = Wire.line(command)
            XCTAssertEqual(try json(line), ["type": "set_wallpaper_motion_details", "on": on])
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line), command)
        }
        var fields = try JSONSerialization.jsonObject(with: stateExample()) as! [String: Any]
        fields.removeValue(forKey: "wallpaper_motion_details")
        let data = try JSONSerialization.data(withJSONObject: fields)
        let legacy = try Wire.decoder().decode(AgentState.self, from: data)
        XCTAssertEqual(try json(Wire.encoder().encode(Message.state(legacy))), try json(data))
        XCTAssertNil(legacy.wallpaperMotionDetails)
        XCTAssertFalse(legacy.canSelectMotionDetails)
        XCTAssertNil(legacy.selectMotionDetails(true))
        XCTAssertEqual(legacy.selectMotionLevel(.vivid), .setWallpaperMotionLevel(.vivid))
    }

    func testMotionDetailsAreSharedAndRequireAnEnabledSupportedScene() throws {
        var state = try Wire.decoder().decode(AgentState.self, from: stateExample())
        XCTAssertEqual(state.wallpaperMotionDetails, false)
        for scene in WinterScene.allCases {
            state.wallpaperScene = scene.id
            XCTAssertTrue(state.canSelectMotionDetails)
            XCTAssertNil(state.selectMotionDetails(false))
            XCTAssertEqual(state.selectMotionDetails(true), .setWallpaperMotionDetails(true))
        }
        state.wallpaperMotionDetails = true
        XCTAssertNil(state.selectMotionDetails(true))
        XCTAssertEqual(state.selectMotionDetails(false), .setWallpaperMotionDetails(false))
        XCTAssertEqual(state.wallpaperMotionLevel, .natural)
        state.wallpaperChanging = true
        XCTAssertNil(state.selectMotionDetails(false))
        state.wallpaperChanging = false
        state.wallpaperMotion = false
        XCTAssertNil(state.selectMotionDetails(false))
        XCTAssertEqual(state.wallpaperMotionDetails, true)
        state.wallpaperMotion = true
        state.wallpaperMotionScenes = []
        XCTAssertNil(state.selectMotionDetails(false))
    }

    func testMotionLevelSelectionRequiresAnEnabledSupportedScene() throws {
        let line = try stateExample()
        var state = try Wire.decoder().decode(AgentState.self, from: line)
        state.wallpaperMotionScenes = WinterScene.allCases.map(\.id)
        XCTAssertEqual(state.wallpaperMotionLevel, .natural)
        for scene in WinterScene.allCases {
            state.wallpaperScene = scene.id
            XCTAssertEqual(state.sceneMotion, true)
            XCTAssertNil(state.selectMotionLevel(.natural))
            XCTAssertEqual(state.selectMotionLevel(.vivid), .setWallpaperMotionLevel(.vivid))
        }
        state.wallpaperChanging = true
        XCTAssertNil(state.selectMotionLevel(.gentle))
        state.wallpaperChanging = false
        state.wallpaperMotion = false
        XCTAssertEqual(state.sceneMotion, false)
        XCTAssertNil(state.selectMotionLevel(.gentle))
        state.wallpaperMotion = true
        state.wallpaperMotionScenes = ["aurora-fjord"]
        state.wallpaperScene = "pine-valley"
        XCTAssertNil(state.selectMotionLevel(.gentle))
        state.wallpaperScene = "aurora-fjord"
        XCTAssertEqual(state.selectMotionLevel(.gentle), .setWallpaperMotionLevel(.gentle))

        var fields = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        fields.removeValue(forKey: "wallpaper_motion_level")
        fields.removeValue(forKey: "wallpaper_motion_scenes")
        let legacy = try Wire.decoder().decode(AgentState.self, from: JSONSerialization.data(withJSONObject: fields))
        XCTAssertEqual(legacy.sceneMotion, true)
        XCTAssertNil(legacy.wallpaperMotionLevel)
        XCTAssertNil(legacy.selectMotionLevel(.vivid))
    }

    func testWallpaperControlsWaitForDesktopConfirmation() throws {
        let line = try stateExample()
        var fields = try JSONSerialization.jsonObject(with: line) as! [String: Any]
        fields["wallpaper_available"] = true
        fields["wallpaper_blocker"] = nil
        fields["wallpaper_scenes"] = ["pine-valley", "aurora-fjord"]
        fields["wallpaper_scene"] = "pine-valley"

        for enabled in [false, true] {
            fields["wallpaper"] = enabled
            for changing: Bool? in [true, false, nil] {
                fields["wallpaper_changing"] = changing
                let data = try JSONSerialization.data(withJSONObject: fields)
                let state = try Wire.decoder().decode(AgentState.self, from: data)
                XCTAssertEqual(state.wallpaperChanging, changing)
                XCTAssertEqual(state.canToggleWallpaper, changing != true)
                XCTAssertEqual(state.winterScenes, [.pineValley, .auroraFjord])
                XCTAssertEqual(state.selectScene(.auroraFjord),
                               changing == true ? nil : .setWallpaperScene("aurora-fjord"))
            }
        }
    }

    func testACommandIsOneLine() throws {
        for command in [Command.setScreen(key: "a", on: false), .setFps(60), .setLaunchAtLogin(true)] {
            let line = Wire.line(command)
            XCTAssertEqual(line.last, 0x0A)
            XCTAssertEqual(line.filter { $0 == 0x0A }.count, 1)
            XCTAssertEqual(try Wire.decoder().decode(Command.self, from: line.dropLast()), command)
        }
    }
}
