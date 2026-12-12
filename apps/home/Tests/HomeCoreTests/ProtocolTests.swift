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
        XCTAssertEqual(kinds.count, 11, "one example of each kind")
    }

    func testTheExampleStateIsThisVersion() throws {
        let line = try XCTUnwrap(Self.examples.first { try! json($0)["type"] as? String == "state" })
        guard case .state(let state) = try Wire.decoder().decode(Message.self, from: line) else {
            return XCTFail("a state")
        }
        XCTAssertEqual(state.version, protocolVersion)
        XCTAssertEqual(state.dockSupport, .estimated)
        XCTAssertEqual(state.screens.map(\.on), [true, false])
    }

    func testACommandIsOneLine() {
        let line = Wire.line(.setScreen(key: "a", on: false))
        XCTAssertEqual(line.last, 0x0A)
        XCTAssertEqual(line.filter { $0 == 0x0A }.count, 1)
    }
}
