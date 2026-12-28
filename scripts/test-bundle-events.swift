// Two real Home connections to the bundled agent in the shell test's temporary profile.
import Foundation

private struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

@main
@MainActor
struct BundleEvents {
    static func main() async {
        do {
            try await check()
        } catch {
            FileHandle.standardError.write(Data("Bundle events test failed: \(error)\n".utf8))
            exit(1)
        }
    }

    static func waitFor(_ label: String, _ ready: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(8)
        while !ready() {
            guard .now < deadline else { throw Failure(label) }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    static func check() async throws {
        let args = CommandLine.arguments
        guard args.count == 3, args[1].hasPrefix("/tmp/mistle-events.") else {
            throw Failure("Use test-bundle-events.sh with a throwaway profile.")
        }
        let folder = URL(fileURLWithPath: args[1], isDirectory: true)
        let settings = folder.appendingPathComponent("settings.json")
        let socket = folder.appendingPathComponent("agent.sock").path
        let first = Agent(path: socket), second = Agent(path: socket)
        let clients = [first, second]
        clients.forEach { $0.connect() }
        try await waitFor("Home could not connect") { clients.allSatisfy { $0.state != nil } }
        let restart = args[2] == "restart"
        let hasCat = ProcessInfo.processInfo.environment["MISTLE_EXPECT_CAT"] == "1"
        for client in clients {
            guard let s = client.state, s.paused, !s.wallpaper, s.wallpaperAvailable,
                  s.wallpaperScene == "pine-valley", s.wallpaperMotionLevel == .vivid,
                  s.fps == 20, s.hesperRunning == false, s.hesperAvailable == false,
                  s.snowplowAvailable == false, s.snowplowRunning == false,
                  s.snowplowAuto == restart, s.treeSize == (restart ? 130 : 100),
                  s.snowfall == !restart, s.automaticWeather == restart
            else { throw Failure("Unexpected initial state on \(args[2])") }
            guard s.catEnabled == (hasCat ? !restart : nil),
                  s.catCoat == (hasCat ? (restart ? .black : .ginger) : nil)
            else { throw Failure("Wrong 3D availability, default or restored coat") }
        }
        // At its start Mistle can add the displays it finds.
        let before = try Data(contentsOf: settings)
        for command in [Command.inviteHesper, .runSnowplow] {
            first.send(command)
            try await waitFor("Missing pause feedback") { first.problem?.contains("resume") == true }
        }
        guard second.problem == nil, try Data(contentsOf: settings) == before else {
            throw Failure("A rejected command affected a peer or the saved file")
        }
        if !restart {
            // Fail only the temporary profile's atomic write. The next successful
            // edit must save both choices, even when it comes from the other client.
            let partial = folder.appendingPathComponent("settings.partial")
            try FileManager.default.createDirectory(at: partial, withIntermediateDirectories: false)
            first.send(.setSnowplowAuto(true))
            try await waitFor("Missing write failure or changed live state") {
                first.problem?.contains("save") == true && clients.allSatisfy {
                    $0.state?.snowplowAuto == true && $0.state?.status.contains("not saved") == true
                }
            }
            guard try Data(contentsOf: settings) == before, first.problem == second.problem else {
                throw Failure("Failed write damaged the file or left clients out of sync")
            }
            try FileManager.default.removeItem(at: partial)
            second.send(.setTreeSize(130))
            try await waitFor("Recovery did not reach both clients") {
                clients.allSatisfy {
                    $0.state?.treeSize == 130 && $0.state?.status.contains("not saved") == false
                }
            }
            guard clients.allSatisfy({ $0.problem == nil }) else {
                throw Failure("Stale save warning after a successful retry by another client")
            }
            // Turning automatic weather on brings the snow back; turning the snow off keeps both.
            for (command, snowfall, automatic) in [
                (Command.setSnowfall(false), false, false), (.setAutomaticWeather(true), true, true),
                (.setSnowfall(false), false, true),
            ] {
                first.send(command)
                try await waitFor("A weather switch did not reach both clients") {
                    clients.allSatisfy {
                        $0.state?.snowfall == snowfall && $0.state?.automaticWeather == automatic
                    }
                }
            }
        } else {
            second.send(.setSnowplowAuto(false))
            try await waitFor("Opt-out did not reach both clients") {
                clients.allSatisfy { $0.state?.snowplowAuto == false }
            }
        }
        if hasCat {
            // On by default; the first launch turns it off, and that must last.
            first.send(.setCatEnabled(restart))
            for coat in CatCoat.allCases {
                second.send(.setCatCoat(coat))
                try await waitFor("Coat change did not reach both clients") {
                    clients.allSatisfy {
                        $0.state?.catEnabled == restart && $0.state?.catCoat == coat
                    }
                }
            }
            second.send(.setCatCoat(.black))
            try await waitFor("Final coat did not reach both clients") {
                clients.allSatisfy { $0.state?.catCoat == .black }
            }
        }
        let data = try Data(contentsOf: settings)
        let transient = ["hesper_running", "hesper_available", "snowplow_running", "snowplow_available", "settings_error"]
        guard let saved = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              saved["snowplow_auto"] as? Bool == !restart, saved["tree_size"] as? Int == 130,
              saved["paused"] as? Bool == true, transient.allSatisfy({ saved[$0] == nil })
        else { throw Failure("Incorrect saved settings") }
        if hasCat {
            guard saved["cat_enabled"] as? Bool == restart, saved["cat_coat"] as? String == "black"
            else { throw Failure("Incorrect saved 3D settings") }
        }
        print("Home and agent verified on \(args[2]) launch.")
    }
}
