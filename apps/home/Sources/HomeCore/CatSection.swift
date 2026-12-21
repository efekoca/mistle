import SwiftUI

struct CatControls {
    let enabled: Bool
    let coat: CatCoat
    let preview3D: Bool?
    static let note = "Walks along the bottom of the screen and the Dock, and plays with snowballs. You can pet it or carry it."
    static let previewNote = "Turn off to use the 2D cat. Roll a snowball toward the cat; it may bat it back or pounce."

    init?(_ state: AgentState) {
        guard let enabled = state.catEnabled, let coat = state.catCoat else { return nil }
        self.enabled = enabled
        self.coat = coat
        preview3D = state.catPreview
    }

    func selectPreview3D(_ on: Bool) -> Command? {
        guard enabled, let preview3D, preview3D != on else { return nil }
        return .setCatPreview(on)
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
                ActivityHeader(title: "Cat", icon: "tile-cat", note: CatControls.note, muted: !controls.enabled) {
                    Toggle(isOn: Binding(get: { controls.enabled }, set: { send(.setCatEnabled($0)) })) { EmptyView() }
                        .accessibilityLabel("Desktop Cat")
                        .accessibilityValue(controls.enabled ? "On" : "Off")
                }
                ChoiceRow(label: "Coat", choices: CatCoat.allCases, title: \.title, swatch: \.swatch,
                          selection: Binding(
                            get: { controls.coat },
                            set: { if controls.enabled && $0 != controls.coat { send(.setCatCoat($0)) } }
                          ))
                    .accessibilityLabel("Cat Coat")
                    .accessibilityValue(controls.coat.title)
                    .disabled(!controls.enabled)
                    .padding(.top, 12).topRule().padding(.top, 8)
                if let preview = controls.preview3D {
                    Toggle("3D Cat", isOn: Binding(
                        get: { preview }, set: { if let command = controls.selectPreview3D($0) { send(command) } }
                    ))
                    .accessibilityLabel("3D Cat")
                    .accessibilityValue(preview ? "On" : "Off")
                    .accessibilityHint(CatControls.previewNote)
                    .disabled(!controls.enabled)
                    .padding(.top, 12).topRule().padding(.top, 8)
                    Note(CatControls.previewNote).accessibilityHidden(true)
                }
            }
        }
    }
}
