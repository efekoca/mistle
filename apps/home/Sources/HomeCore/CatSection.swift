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
        if let name = state.catName {
            purrTitle = tr("{0}’s Purr", name)
            purrNote = tr("A quiet purr when {0} is petted or falls asleep. Mistle makes no other sound.", name)
            boxNote = tr("A gift box with a soft blanket. {0} naps in it. Drag it to where you want it.", name)
            note = tr("{0} walks along the bottom of the screen and the Dock, and plays with snowballs. Click to pet, or drag to carry your cat onto a window.", name)
        } else {
            purrTitle = tr("The Cat’s Purr")
            purrNote = tr("A quiet purr when the cat is petted or falls asleep. Mistle makes no other sound.")
            boxNote = tr("A gift box with a soft blanket. The cat naps in it. Drag it to where you want it.")
            note = tr("The cat walks along the bottom of the screen and the Dock, and plays with snowballs. Click to pet, or drag to carry your cat onto a window.")
        }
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
    @State private var sizeEdit = SizeEdit()

    var body: some View {
        if let controls = CatControls(state) {
            Card(spacing: 4) {
                ActivityHeader(title: tr("Cat"), icon: "tile-cat", note: controls.note, muted: !controls.enabled) {
                    Toggle(isOn: Binding(get: { controls.enabled }, set: { send(.setCatEnabled($0)) })) { EmptyView() }
                        .accessibilityLabel(tr("Desktop Cat"))
                        .accessibilityValue(controls.enabled ? tr("On") : tr("Off"))
                }
                if let name = state.catName, let placeholder = state.catDefaultName, let limit = state.catNameLimit {
                    CatNameField(name: name, placeholder: placeholder, limit: limit, send: send)
                        .disabled(!controls.enabled)
                        .padding(.top, 12).topRule().padding(.top, 8)
                }
                ChoiceRow(label: tr("Coat"), choices: CatCoat.allCases, title: \.title, swatch: \.swatch,
                          selection: Binding(
                            get: { controls.coat },
                            set: { if controls.enabled && $0 != controls.coat { send(.setCatCoat($0)) } }
                          ))
                    .accessibilityLabel(tr("Cat Coat"))
                    .accessibilityValue(controls.coat.title)
                    .disabled(!controls.enabled)
                    .padding(.top, 8)
                if let size = state.catSize {
                    SizeRow(saved: size, scale: SizeScale(sizes: 80...200), name: tr("Cat size"),
                            help: tr("Resize the cat and the Cozy Box on every screen from {0} to {1}.",
                                     tr("{0}%", 80), tr("{0}%", 200)),
                            reset: (tr("Reset cat size to {0}", tr("{0}%", 100)),
                                    tr("Reset cat size to {0}.", tr("{0}%", 100))),
                            edit: $sizeEdit) { send(.setCatSize($0)) }
                        .disabled(!controls.enabled)
                        .padding(.top, 8).topRule().padding(.top, 8)
                }
                if let on = state.cozyBox {
                    Toggle(label: tr("Cozy Box"), isOn: Binding(
                        get: { on }, set: { send(.setCozyBox($0)) }))
                        .accessibilityLabel(tr("Cozy Box"))
                        .accessibilityValue(on ? tr("On") : tr("Off"))
                        .accessibilityHint(controls.boxNote)
                        .disabled(!controls.enabled)
                        .padding(.top, 12).topRule().padding(.top, 8)
                    Note(controls.boxNote).accessibilityHidden(true)
                }
                if let on = state.catPurr {
                    Toggle(controls.purrTitle, isOn: Binding(
                        get: { on }, set: { send(.setCatPurr($0)) }))
                        .accessibilityLabel(controls.purrTitle)
                        .accessibilityValue(on ? tr("On") : tr("Off"))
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
                Text(label: tr("Name")).accessibilityHidden(true)
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    TextField(tr("Name"), text: Binding(
                        get: { edit.draft ?? saved }, set: { edit.draft = $0 }
                    ), prompt: Text(verbatim: placeholder).foregroundColor(.soft))
                        .labelsHidden().textFieldStyle(.plain)
                        .focused($focused)
                        .accessibilityLabel(tr("Cat Name"))
                        .accessibilityHint(tr("Use up to {0} characters. Leave blank for {1}.", limit, placeholder))
                        .onSubmit(commit)
                        .onChange(of: focused) { _, active in if !active { commit() } }
                        .onChange(of: name) { edit.settle(name: name, placeholder: placeholder) }
                        .onDisappear(perform: commit)
                    Text(label: tr("{0}/{1}", count, limit)).homeFont(11).monospacedDigit().fixedSize()
                        .foregroundStyle(invalid ? Color.red : Color.soft)
                        .opacity(count == 0 ? 0 : 1)
                        .accessibilityLabel(tr("{0} of {1} characters", count, limit))
                }
                .padding(.horizontal, 10).frame(maxWidth: 248 * scale, minHeight: 32)
                .overlay(RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(invalid ? Color.red : focused ? Color.accent : Color.edge)
                    .allowsHitTesting(false))
            }
            if invalid {
                Note(edit.singleLine ? tr("Use up to {0} characters.", limit) : tr("Use a single line without control characters."))
            }
        }
        .opacity(enabled ? 1 : 0.54)
    }
}
