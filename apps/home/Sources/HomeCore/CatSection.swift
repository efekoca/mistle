import SwiftUI

struct CatControls {
    let enabled: Bool
    let coat: CatCoat
    static let note = "Walks along the bottom of the screen and the Dock, and plays with snowballs. You can pet it or carry it."

    init?(_ state: AgentState) {
        guard let enabled = state.catEnabled, let coat = state.catCoat else { return nil }
        self.enabled = enabled
        self.coat = coat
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
            }
        }
    }
}
