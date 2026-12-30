import SwiftUI

struct GiftEdit {
    var layout: TreeGifts
    var selected = 0

    var current: TreeGifts.Gift? {
        guard layout.items.indices.contains(selected) else { return nil }
        return layout.items[selected]
    }

    mutating func move(to x: CGFloat) {
        guard current != nil, x.isFinite else { return }
        let range = TreeGifts.range
        layout.items[selected].x = min(range.upperBound, max(range.lowerBound, (x * 2).rounded() / 2))
    }

    mutating func add() {
        guard layout.items.count < TreeGifts.limit else { return }
        let slots: [CGFloat] = [16, 34, 112, 92, 64, 48]
        var best = slots[0]
        var distance: CGFloat = -1
        for x in slots {
            let nearest = layout.items.map { abs($0.x - x) }.min() ?? .infinity
            if nearest > distance {
                best = x
                distance = nearest
            }
            if nearest >= 12 { break }
        }
        let styles = TreeGifts.Style.allCases
        let style = styles[(layout.items.last?.style.rawValue ?? 0) % styles.count]
        layout.enabled = true
        selected = layout.items.count
        layout.items.append(.init(style: style, x: best))
    }

    mutating func remove() {
        guard current != nil else { return }
        layout.items.remove(at: selected)
        selected = min(selected, max(0, layout.items.count - 1))
    }

    mutating func reorder(_ offset: Int) {
        guard current != nil, layout.items.indices.contains(selected + offset) else { return }
        layout.items.swapAt(selected, selected + offset)
        selected += offset
    }
}

struct GiftTargets: View {
    @Binding var edit: GiftEdit
    let scale: CGFloat
    @FocusState private var focused: Int?
    @State private var dragStart: CGFloat?

    var body: some View {
        GeometryReader { proxy in
            let top = (proxy.size.height - 219 * scale) / 2
            ForEach(edit.layout.items.indices, id: \.self) { index in
                let gift = edit.layout.items[index]
                target(index, gift)
                    .position(x: proxy.size.width / 2 + (gift.x - 65) * scale,
                              y: top + (gift.frame.midY + 19) * scale)
            }
        }
        .onChange(of: focused) { _, index in
            if let index, edit.layout.items.indices.contains(index) { edit.selected = index }
        }
    }

    private func target(_ index: Int, _ gift: TreeGifts.Gift) -> some View {
        let active = edit.selected == index
        let shape = RoundedRectangle(cornerRadius: 8)
        return shape.stroke(active ? .white : .clear, lineWidth: 2)
            .shadow(color: .black.opacity(0.7), radius: 2)
            .frame(width: gift.frame.width * scale + 6, height: gift.frame.height * scale + 6)
            .contentShape(Rectangle())
            .focusable(true, interactions: .edit)
            .focused($focused, equals: index)
            .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .global)
                .onChanged { value in
                    if dragStart == nil {
                        focused = index
                        edit.selected = index
                        dragStart = gift.x
                    }
                    if let dragStart, value.translation.width != 0 || gift.x != dragStart {
                        edit.move(to: dragStart + value.translation.width / scale)
                    }
                }
                .onEnded { _ in dragStart = nil })
            .onKeyPress(keys: [.leftArrow, .rightArrow, .delete, .deleteForward]) { press in
                edit.selected = index
                if press.key == .delete || press.key == .deleteForward {
                    remove()
                } else {
                    let step: CGFloat = press.modifiers.contains(.shift) ? 6 : 2
                    edit.move(to: gift.x + (press.key == .leftArrow ? -step : step))
                }
                return .handled
            }
            .accessibilityElement()
            .accessibilityLabel(tr("Gift {0} of {1}, {2}", index + 1, edit.layout.items.count, gift.style.name))
            .accessibilityValue(tr("{0} across tree base", tr("{0}%", gift.percent)))
            .accessibilityHint(tr("Select to change the style. Adjust to move left or right."))
            .accessibilityAddTraits(active ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { edit.selected = index }
            .accessibilityAdjustableAction { direction in
                edit.selected = index
                edit.move(to: gift.x + (direction == .increment ? 2 : -2))
            }
            .accessibilityAction(named: tr("Remove Gift")) {
                edit.selected = index
                remove()
            }
            .help(tr("Drag to move {0}.", gift.style.name))
    }

    private func remove() {
        edit.remove()
        focused = edit.current == nil ? nil : edit.selected
    }
}

struct GiftControls: View {
    @Binding var edit: GiftEdit
    let plain: Bool

    var body: some View {
        Toggle(label: tr("Show Gifts"), isOn: $edit.layout.enabled)
            .help(tr("Hide all gifts without losing their positions."))
        HStack {
            Button { edit.remove() } label: { Image(systemName: "minus") }
                .disabled(!edit.layout.enabled || edit.current == nil)
                .accessibilityLabel(tr("Remove Gift"))
                .help(tr("Remove the selected gift."))
            Text(label: tr("{0} of {1}", edit.layout.items.count, TreeGifts.limit)).monospacedDigit()
                .accessibilityLabel(tr("{0} of {1} gifts", edit.layout.items.count, TreeGifts.limit))
            Button { edit.add() } label: { Image(systemName: "plus") }
                .disabled(edit.layout.items.count >= TreeGifts.limit)
                .accessibilityLabel(tr("Add a gift box"))
                .help(tr("Add a gift box under the tree."))
            Spacer()
            Button(label: tr("Reset")) { edit = GiftEdit(layout: TreeGifts()) }
                .disabled(edit.layout == TreeGifts())
                .accessibilityLabel(tr("Reset gifts"))
                .help(tr("Restore the original three gifts."))
        }
        Divider()
        if plain {
            Note(tr("Turn off Plain Tree to bring back your decorations."))
        } else if !edit.layout.enabled {
            Note(tr("Turn on Show Gifts to see your gifts again."))
        } else if let gift = edit.current {
            Text(label: tr("Gift {0} of {1}: {2}", edit.selected + 1, edit.layout.items.count, gift.style.name)).font(.headline)
            HStack(spacing: 8) {
                ForEach(TreeGifts.Style.allCases, id: \.self) { style in
                    styleButton(style, active: gift.style == style)
                }
            }
            HStack {
                Text(label: tr("Position")).font(.headline)
                Spacer()
                Text(label: tr("{0}%", gift.percent)).monospacedDigit().foregroundStyle(Color.soft)
            }
            Slider(value: Binding(get: { edit.current?.x ?? 0 }, set: { edit.move(to: $0) }),
                   in: TreeGifts.range)
                .accessibilityLabel(tr("Gift position"))
                .accessibilityValue(tr("{0} across tree base", tr("{0}%", gift.percent)))
            HStack {
                Button(label: tr("Back")) { edit.reorder(-1) }
                    .disabled(edit.selected == 0)
                    .accessibilityLabel(tr("Send Back"))
                    .help(tr("Move this gift behind the previous one."))
                Button(label: tr("Forward")) { edit.reorder(1) }
                    .disabled(edit.selected + 1 == edit.layout.items.count)
                    .accessibilityLabel(tr("Bring Forward"))
                    .help(tr("Move this gift in front of the next one."))
            }
            .buttonStyle(HomeButton(wide: true))
        } else {
            Note(tr("Press + to add a gift, or Reset to restore the original three."))
        }
    }

    private func styleButton(_ style: TreeGifts.Style, active: Bool) -> some View {
        Button {
            if edit.current != nil { edit.layout.items[edit.selected].style = style }
        } label: {
            if let image = TreeArtwork.gift(style) {
                VStack(spacing: 4) {
                    Image(decorative: image, scale: 3).frame(height: 40, alignment: .bottom)
                    Text(style.shortName).homeFont(11)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, minHeight: 74)
                .background(Color.well, in: .rect(cornerRadius: 8))
                .overlay {
                    if active { RoundedRectangle(cornerRadius: 8).strokeBorder(Color.accent, lineWidth: 2) }
                }
                .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(style.name)
        .accessibilityHint(tr("Change the selected gift’s style."))
        .accessibilityAddTraits(active ? .isSelected : [])
        .help(style.name)
    }
}
