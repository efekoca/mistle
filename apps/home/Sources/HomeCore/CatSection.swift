import SwiftUI

struct CatControls {
    let enabled: Bool
    let coat: CatCoat
    let note: String
    let boxNote: String
    let purrTitle: String
    let purrNote: String

    init?(_ state: AgentState) {
        guard let enabled = state.catEnabled, let coat = state.catCoat else { return nil }
        self.enabled = enabled
        self.coat = coat
        let name = state.catName ?? "The cat"
        purrTitle = "\(state.catName ?? "The Cat")’s Purr"
        purrNote = "A quiet purr when \(state.catName ?? "the cat") is petted or falls asleep. Mistle makes no other sound."
        boxNote = "A gift box with a soft blanket. \(name) naps in it now and then. Drag it to where you want it."
        note = "\(name) walks along the bottom of the screen and the Dock, and plays with snowballs. Click to pet it, or drag to carry it, even onto a window."
    }
}

private extension CatCoat {
    var swatch: Color {
        switch self {
        case .ginger: Color(rgb: 0xE89149)
        case .grey: Color(rgb: 0x919BAA)
        case .black: Color(rgb: 0x252835)
        case .white: Color(rgb: 0xFFFCF4)
        }
    }
}

struct CatSection: View {
    let state: AgentState
    let send: (Command) -> Void

    var body: some View {
        if let controls = CatControls(state) {
            Card(spacing: 4) {
                ActivityHeader(title: "Cat", icon: "tile-cat", note: controls.note, muted: !controls.enabled) {
                    Toggle(isOn: Binding(get: { controls.enabled }, set: { send(.setCatEnabled($0)) })) { EmptyView() }
                        .accessibilityLabel("Desktop Cat")
                        .accessibilityValue(controls.enabled ? "On" : "Off")
                }
                if let name = state.catName, let placeholder = state.catDefaultName, let limit = state.catNameLimit {
                    CatNameField(name: name, placeholder: placeholder, limit: limit, send: send)
                        .disabled(!controls.enabled)
                        .padding(.top, 12).topRule().padding(.top, 8)
                }
                ChoiceRow(label: "Coat", choices: CatCoat.allCases, title: \.title, swatch: \.swatch,
                          selection: Binding(
                            get: { controls.coat },
                            set: { if controls.enabled && $0 != controls.coat { send(.setCatCoat($0)) } }
                          ))
                    .accessibilityLabel("Cat Coat")
                    .accessibilityValue(controls.coat.title)
                    .disabled(!controls.enabled)
                    .padding(.top, 8)
                if let on = state.cozyBox {
                    Toggle("Cozy Box", isOn: Binding(
                        get: { on }, set: { send(.setCozyBox($0)) }))
                        .accessibilityLabel("Cozy Box")
                        .accessibilityValue(on ? "On" : "Off")
                        .accessibilityHint(controls.boxNote)
                        .disabled(!controls.enabled)
                        .padding(.top, 12).topRule().padding(.top, 8)
                    Note(controls.boxNote).accessibilityHidden(true)
                }
                if let on = state.catPurr {
                    Toggle(controls.purrTitle, isOn: Binding(
                        get: { on }, set: { send(.setCatPurr($0)) }))
                        .accessibilityLabel(controls.purrTitle)
                        .accessibilityValue(on ? "On" : "Off")
                        .accessibilityHint(controls.purrNote)
                        .disabled(!controls.enabled)
                        .padding(.top, 12).topRule().padding(.top, 8)
                    Note(controls.purrNote).accessibilityHidden(true)
                }
            }
        }
    }
}

struct CatNameEdit {
    var draft: String?

    private var trimmed: String { (draft ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
    var count: Int { trimmed.count }
    var fitsMessage: Bool { trimmed.utf8.count <= 4096 }
    var singleLine: Bool {
        !(draft ?? "").unicodeScalars.contains { scalar in
            switch scalar.properties.generalCategory {
            case .control, .lineSeparator, .paragraphSeparator: true
            default: false
            }
        }
    }

    /// Keeps the draft until the agent has the name. The old one, shown meanwhile in a field being
    /// edited, comes back as if it had been typed.
    mutating func commit(name: String, placeholder: String, limit: Int) -> Command? {
        guard draft != nil, singleLine, fitsMessage, count <= limit else { return nil }
        settle(name: name, placeholder: placeholder)
        return draft == nil ? nil : .setCatName(trimmed)
    }

    mutating func settle(name: String, placeholder: String) {
        if (trimmed.isEmpty ? placeholder : trimmed) == name { draft = nil }
    }
}

private struct CatNameField: View {
    let name: String
    let placeholder: String
    let limit: Int
    let send: (Command) -> Void
    @State private var edit = CatNameEdit()
    @FocusState private var focused: Bool
    @Environment(\.isEnabled) private var enabled
    @Environment(\.homeTextScale) private var scale

    private func commit() {
        if let command = edit.commit(name: name, placeholder: placeholder, limit: limit) {
            send(command)
        }
    }

    var body: some View {
        let saved = name == placeholder ? "" : name
        let count = edit.draft == nil ? saved.count : edit.count
        let invalid = !edit.singleLine || !edit.fitsMessage || count > limit
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text("Name").accessibilityHidden(true)
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    TextField("Name", text: Binding(
                        get: { edit.draft ?? saved }, set: { edit.draft = $0 }
                    ), prompt: Text(verbatim: placeholder).foregroundColor(.soft))
                        .labelsHidden().textFieldStyle(.plain)
                        .focused($focused)
                        .accessibilityLabel("Cat Name")
                        .accessibilityHint("Use up to \(limit) characters. Leave blank for \(placeholder).")
                        .onSubmit(commit)
                        .onChange(of: focused) { _, active in if !active { commit() } }
                        .onChange(of: name) { edit.settle(name: name, placeholder: placeholder) }
                        .onDisappear(perform: commit)
                    Text("\(count)/\(limit)").homeFont(11).monospacedDigit().fixedSize()
                        .foregroundStyle(invalid ? Color.red : Color.soft)
                        .opacity(count == 0 ? 0 : 1)
                        .accessibilityLabel("\(count) of \(limit) characters")
                }
                .padding(.horizontal, 10).frame(maxWidth: 248 * scale, minHeight: 32)
                .overlay(RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(invalid ? Color.red : focused ? Color.accent : Color.edge)
                    .allowsHitTesting(false))
            }
            if invalid {
                Note(edit.singleLine ? "Use up to \(limit) characters." : "Use a single line without control characters.")
            }
        }
        .opacity(enabled ? 1 : 0.54)
    }
}
