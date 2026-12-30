// The code is written in English. Every text people read goes through `tr`, which looks up its
// Turkish by the English in the file that the agent uses too (crates/effects-core/src/tr.json).

import Foundation
import Observation
import os

public enum Language: String, Codable, CaseIterable, Sendable {
    case english = "en", turkish = "tr"

    /// Every language goes by its own name.
    var title: String { self == .english ? "English" : "Türkçe" }

    /// The user's region with this language, for dates and numbers.
    public var locale: Locale {
        Locale(languageCode: .init(rawValue), languageRegion: Locale.current.region)
    }

    // Tracking reads from tr() updates even views with unchanged inputs, without losing drafts.
    @Observable final class Voice: Sendable {
        private let storage = OSAllocatedUnfairLock(initialState: Language.english)
        let translate: @Sendable (String) -> String

        init(translate: @escaping @Sendable (String) -> String = { Words.turkish[$0] ?? $0 }) {
            self.translate = translate
        }

        var language: Language {
            get {
                access(keyPath: \.language)
                return storage.withLock { $0 }
            }
            set {
                guard language != newValue else { return }
                withMutation(keyPath: \.language) { storage.withLock { $0 = newValue } }
            }
        }
    }

    // The app shares one voice. Tests can render a different language in their own task.
    @TaskLocal static var current = Voice()

    public static var spoken: Language { current.language }

    /// The language in the agent's settings, to speak until the agent itself is heard.
    public static func saved(in folder: URL) -> Language {
        struct Settings: Decodable { var language: Language? }
        let file = try? Data(contentsOf: folder.appendingPathComponent("settings.json"))
        return file.flatMap { try? JSONDecoder().decode(Settings.self, from: $0) }?.language ?? .english
    }

    public func speak() { Self.current.language = self }
}

enum Words {
    static let turkish = Bundle.main.url(forResource: "tr", withExtension: "json").flatMap(read) ?? [:]

    static func read(_ file: URL) -> [String: String]? {
        try? JSONDecoder().decode([String: String].self, from: Data(contentsOf: file))
    }

    /// Puts `values` where `text` says `{0}`, `{1}` and so on.
    static func fill(_ text: String, _ values: [Any]) -> String {
        guard !values.isEmpty else { return text }
        return text.replacing(/\{(\d)(?::(\w+))?\}/) { place in
            let value = String(describing: values[Int(place.1)!])
            return place.2.map { inflected(value, String($0)) } ?? value
        }
    }

    /// A name with a Turkish ending that follows its last vowel, as in Kiri’nin and Pamuk’u.
    static func inflected(_ name: String, _ ending: String) -> String {
        let vowels: [Character: String] = [
            "a": "ı", "ı": "ı", "â": "ı", "e": "i", "i": "i", "î": "i",
            "o": "u", "u": "u", "û": "u", "ö": "ü", "ü": "ü",
        ]
        let letters = name.lowercased(with: Locale(identifier: "tr")).precomposedStringWithCanonicalMapping.filter(\.isLetter)
        let vowel = letters.last { vowels[$0] != nil }.flatMap { vowels[$0] } ?? "i"
        let joined = letters.last.map { vowels[$0] != nil } ?? false
        return name + "’" + (ending == "nin" ? (joined ? "n" : "") + vowel + "n" : (joined ? "y" : "") + vowel)
    }
}

/// `english` in the language the user chose, with `values` where it says `{0}`, `{1}` and so on.
func tr(_ english: String, _ values: Any...) -> String {
    Words.fill(Language.spoken == .turkish ? Language.current.translate(english) : english, values)
}

/// `text` in small letters, for a label inside a sentence.
func lower(_ text: String) -> String {
    text.lowercased(with: Language.spoken.locale)
}
