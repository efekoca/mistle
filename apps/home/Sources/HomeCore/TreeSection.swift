import SwiftUI

struct TreeSizeEdit {
    private(set) var draft: Int?

    mutating func set(_ percent: Int, saved: Int) -> Command? {
        // Keyboard and accessibility adjustments can arrive outside a drag.
        guard draft != nil else { return percent == saved ? nil : .setTreeSize(percent) }
        draft = percent
        return nil
    }

    mutating func editingChanged(_ editing: Bool, saved: Int) -> Command? {
        if editing {
            draft = saved
            return nil
        }
        defer { draft = nil }
        guard let draft, draft != saved else { return nil }
        return .setTreeSize(draft)
    }
}

struct TreeSection: View {
    let tree: TreeDesign
    var gifts: TreeGifts?
    let treeSize: Int?
    let paused: Bool
    let send: (Command) -> Void
    @Environment(\.homeTextScale) private var textScale
    @State private var editing = false
    @State private var sizeEdit = TreeSizeEdit()

    private var percent: Int { sizeEdit.draft ?? treeSize ?? 100 }

    var body: some View {
        Card(spacing: 12) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 16) {
                    picture
                    controls.frame(minWidth: 240, idealWidth: 260)
                }
                VStack(spacing: 8) {
                    picture
                    controls
                }
            }
            ChoiceRow(label: tr("Light Effect"), choices: TreeDesign.LightMode.allCases,
                      title: \.title, selection: Binding(get: { tree.lightMode }, set: { mode in
                var updated = tree
                updated.lightMode = mode
                if updated != tree { send(.setTree(updated)) }
            }))
            .disabled(tree.plain || tree.lights == .off)
            .help(tree.lights == .off && !tree.plain
                  ? tr("The lights are off. Choose Decorate to turn them on.")
                  : tr("Choose what the lights on the tree do. They stay steady while Reduce Motion is on."))
            .padding(.top, 12).topRule()
            AdaptiveRow {
                VStack(alignment: .leading, spacing: 4) {
                    Note(tr("Your decorations return just as you left them when you turn off Plain Tree."))
                    if paused { Note(tr("Resume effects to see the tree on your desktop.")) }
                    if treeSize != nil {
                        Note(tr("Drag the trunk or branches in any direction on your desktop. Each screen remembers its own position."))
                    } else {
                        Note(tr("Enabled screens share one design. Drag the tree left or right on your desktop to move it."))
                    }
                }
                .frame(idealWidth: 240 * textScale, maxWidth: .infinity, alignment: .leading)
            } actions: {
                if treeSize != nil {
                    Button(label: tr("Reset Position")) { send(.resetTreePositions) }
                        .accessibilityHint(tr("Restores the default position on every screen without changing size or decorations."))
                        .help(tr("Reset the tree’s position on every screen. Size and decorations stay the same."))
                }
            }
            .padding(.top, 12).topRule()
        }
    }

    private var picture: some View {
        // Keep the slider stationary while the tree grows inside the thumbnail.
        let scale = 0.65 + CGFloat(percent - 100) * 0.0015
        let width = tree.plain ? 130 : (gifts?.width ?? 130)
        return TreePicture(tree: tree, gifts: gifts, scale: min(scale, 94 / width))
            .frame(width: 96, height: 160)
            .background(EllipticalGradient(colors: [Color(rgb: 0x2B6982), Color(rgb: 0x0B1730)],
                                           center: UnitPoint(x: 0.45, y: 0.46), endRadiusFraction: 0.76))
            .clipShape(.rect(cornerRadius: 8))
    }

    private var controls: some View {
        VStack(spacing: 0) {
            AdaptiveRow {
                Heading(tr("Christmas Tree"))
            } actions: {
                Button(label: tr("Decorate…")) { editing = true }
                    .help(tr("Decorate your tree even when it’s hidden."))
                    .sheet(isPresented: $editing) {
                        TreeEditor(draft: tree, gifts: gifts) { design, boxes in
                            // The menu can change visibility while this sheet is open.
                            var updated = design
                            updated.enabled = tree.enabled
                            updated.lightMode = tree.lightMode
                            if updated != tree { send(.setTree(updated)) }
                            if let boxes, let gifts, boxes != gifts { send(.setTreeGifts(boxes)) }
                        }
                        .id(gifts != nil)
                    }
            }
            .padding(.bottom, 8)
            Toggle(label: tr("Show Tree"), isOn: Binding(get: { tree.enabled }, set: { on in
                var updated = tree
                updated.enabled = on
                send(.setTree(updated))
            }))
            .help(tr("Show your Christmas tree on every enabled screen."))
            .frame(minHeight: 40)
            Toggle(label: tr("Plain Tree"), isOn: Binding(get: { tree.plain }, set: { plain in
                var updated = tree
                updated.plain = plain
                send(.setTree(updated))
            }))
            .help(tr("Hide the ornaments, star, lights and gifts. Snow stays as you set it."))
            .frame(minHeight: 40).topRule()
            if let treeSize {
                HStack {
                    Text(label: tr("Size"))
                    Slider(value: Binding(
                        get: { Double(percent) },
                        set: { value in
                            if let command = sizeEdit.set(Int(value.rounded()), saved: treeSize) { send(command) }
                        }
                    ), in: 60...150, step: 5) { editing in
                        if let command = sizeEdit.editingChanged(editing, saved: treeSize) { send(command) }
                    }
                    .labelsHidden()
                    .controlSize(.small)
                    .accessibilityLabel(tr("Tree size"))
                    .accessibilityValue(tr("{0} percent", percent))
                    .help(tr("Resize the tree on every screen from {0} to {1}.", tr("{0}%", 60), tr("{0}%", 150)))
                    Text(label: tr("{0}%", percent)).homeFont(12).monospacedDigit().frame(minWidth: 36, alignment: .trailing)
                        .accessibilityHidden(true)
                    Button {
                        send(.setTreeSize(100))
                    } label: {
                        HomeIcon("revert", 16).frame(width: 28, height: 28)
                    }
                    .buttonStyle(.plain)
                    .disabled(percent == 100)
                    .accessibilityLabel(tr("Reset tree size to {0}", tr("{0}%", 100)))
                    .help(tr("Reset tree size to {0}.", tr("{0}%", 100)))
                }
                .frame(minHeight: 40).topRule()
            }
        }
    }
}

struct TreeEditor: View {
    enum Mode { case ornaments, gifts }

    @State private var draft: TreeDesign
    @State private var edit: GiftEdit
    @State private var before: (tree: TreeDesign, gifts: TreeGifts)
    @State private var askingToDiscard = false
    @State private var mode: Mode
    private let supportsGifts: Bool
    private let save: (TreeDesign, TreeGifts?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var selected = 0
    @State private var showSpots = true
    @State private var layouts = TreeDesign.Layouts()
    @Environment(\.homeTextScale) private var textScale
    private var controlsWidth: CGFloat { 226 * max(1, textScale) }
    private var scale: CGFloat { supportsGifts ? 1.7 : 1.8 }
    private var previewWidth: CGFloat { supportsGifts ? 350 : 278 }
    private var previewHeight: CGFloat { supportsGifts ? 476 : 434 }

    init(draft: TreeDesign, gifts: TreeGifts? = nil, mode: Mode = .ornaments,
         save: @escaping (TreeDesign, TreeGifts?) -> Void) {
        let gifts0 = gifts ?? TreeGifts()
        _draft = State(initialValue: draft)
        _edit = State(initialValue: GiftEdit(layout: gifts0))
        _before = State(initialValue: (draft, gifts0))
        _mode = State(initialValue: gifts == nil ? .ornaments : mode)
        supportsGifts = gifts != nil
        self.save = save
    }

    var body: some View {
        VStack(spacing: 18) {
            HStack(spacing: 24) {
                preview
                VStack(alignment: .leading, spacing: 12) {
                    Text(label: tr("Decorate Your Tree")).font(.title2.bold())
                        .frame(minWidth: controlsWidth, alignment: .leading)
                    Toggle(label: tr("Plain Tree"), isOn: $draft.plain)
                    if supportsGifts {
                        Picker(tr("Decorations"), selection: $mode) {
                            Text(label: tr("Ornaments")).tag(Mode.ornaments)
                            Text(label: tr("Gifts")).tag(Mode.gifts)
                        }
                        .labelsHidden()
                        .pickerStyle(.segmented)
                        .frame(maxWidth: .infinity)
                        .accessibilityLabel(tr("Decorations"))
                    }
                    VStack(alignment: .leading, spacing: 12) {
                        if mode == .gifts {
                            GiftControls(edit: $edit, plain: draft.plain).disabled(draft.plain)
                        } else {
                            ornamentControls
                        }
                    }
                    .frame(idealWidth: controlsWidth)
                }
                .frame(minHeight: previewHeight, alignment: .topLeading)
            }
            HStack {
                if mode == .ornaments {
                    Segments(label: tr("Ornament arrangement"), choices: TreeDesign.Arrangement.allCases,
                             title: \.title, outlined: true, selection: Binding(get: { layouts.selection }, set: { choice in
                        layouts.select(choice, in: &draft)
                        showSpots = false
                    }))
                    .frame(width: previewWidth)
                    .disabled(draft.plain)
                    .help(tr("Preview a layout. Mine restores the ornaments you had before trying a layout."))
                } else if !draft.plain && edit.layout.enabled && edit.current != nil {
                    Note(tr("Drag a gift or use the arrow keys. Delete removes it."))
                        .frame(width: previewWidth, alignment: .leading)
                }
                Spacer()
                Button(label: tr("Cancel")) {
                    // Esc may have been meant for something else. A click on Cancel was not.
                    if changed, NSApp.currentEvent?.type == .keyDown { askingToDiscard = true } else { dismiss() }
                }
                .keyboardShortcut(.cancelAction)
                Button(label: tr("Save")) {
                    save(draft, supportsGifts ? edit.layout : nil)
                    dismiss()
                }
                .buttonStyle(HomeButton(primary: true))
                .keyboardShortcut(.defaultAction)
                .help(tr("Save this design for all enabled screens."))
            }
            .frame(minHeight: 36)
            if !draft.enabled { Note(tr("Turn on Show Tree to see your design on the desktop.")) }
        }
        .padding(20)
        .fixedSize()
        .homeStyle()
        .alert(tr("Discard changes?"), isPresented: $askingToDiscard) {
            Button(label: tr("Keep Editing"), role: .cancel) {}
            Button(label: tr("Discard"), role: .destructive) { dismiss() }
        }
    }

    private var changed: Bool { draft != before.tree || edit.layout != before.gifts }

    @ViewBuilder private var ornamentControls: some View {
        Note(draft.plain
             ? tr("Turn off Plain Tree to bring back your decorations.")
             : tr("Select a spot on the tree, then choose an ornament."))
        palette.disabled(draft.plain)
        HStack {
            Button(label: tr("Remove")) {
                showSpots = true
                draft.place(0, at: selected)
            }
                .disabled(draft.ornaments[selected] == 0)
                .help(tr("Remove the selected ornament."))
            Spacer()
            Button(label: tr("Clear All")) {
                showSpots = true
                draft.clear()
            }
                .disabled(!draft.ornaments.contains { $0 != 0 })
                .help(tr("Remove all ornaments from the tree."))
        }
        .disabled(draft.plain)
        Divider()
        HStack {
            Toggle(label: tr("Star"), isOn: $draft.star).disabled(draft.plain).help(tr("Top the tree with a star."))
            Spacer()
            Toggle(label: tr("Snow"), isOn: $draft.snow).help(tr("Cover the branches with snow."))
        }
        VStack(alignment: .leading, spacing: 6) {
            Text(label: tr("Lights")).font(.headline)
            Segments(label: tr("Lights"), choices: TreeDesign.Lights.allCases,
                     title: \.title, outlined: true, selection: $draft.lights)
                .help(tr("Choose warm or colorful lights, or turn them off."))
        }
        .disabled(draft.plain)
    }

    private var preview: some View {
        TreePicture(tree: draft, gifts: supportsGifts ? edit.layout : nil, scale: scale)
            .overlay(alignment: .topLeading) {
                if !draft.plain && mode == .ornaments {
                    ForEach(TreeArtwork.slots.indices, id: \.self, content: spot)
                }
            }
            .frame(width: previewWidth, height: previewHeight)
            .overlay {
                if mode == .gifts && !draft.plain && edit.layout.enabled {
                    GiftTargets(edit: $edit, scale: scale)
                }
            }
            .background { WinterSky() }
            .overlay(alignment: .topTrailing) {
                if !draft.plain && mode == .ornaments {
                    let label = showSpots ? tr("Hide Ornament Guides") : tr("Show Ornament Guides")
                    Button { showSpots.toggle() } label: {
                        Image(systemName: showSpots ? "eye.slash" : "eye")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(.white)
                            .frame(width: 28, height: 28)
                            .background(.black.opacity(0.32), in: Circle())
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text(label))
                    .help(label)
                    .padding(10)
                }
            }
            .clipShape(.rect(cornerRadius: 14))
    }

    private func spot(_ index: Int) -> some View {
        let (x, y) = TreeArtwork.slots[index]
        let ornament = name(draft.ornaments[index])
        return Button {
            selected = index
            showSpots = true
        } label: {
            marker(empty: draft.ornaments[index] == 0, active: selected == index)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(tr("Spot {0} of {1}", index + 1, TreeArtwork.slots.count))
        .accessibilityValue(ornament)
        .accessibilityHint(tr("Select this spot, then choose an ornament."))
        .accessibilityAddTraits(selected == index ? .isSelected : [])
        .help(tr("Spot {0}: {1}", index + 1, ornament))
        .position(x: x * scale, y: (y + 19) * scale)
    }

    private func marker(empty: Bool, active: Bool) -> some View {
        ZStack {
            // Occupied spots display their ornament in the canvas underneath.
            Circle().fill(.clear)
            if empty && showSpots {
                Circle().fill(.black.opacity(0.36))
                    .stroke(.white.opacity(0.55), lineWidth: 1)
                    .frame(width: 22, height: 22)
                Image(systemName: "plus").font(.system(size: 11, weight: .bold))
            }
            if active && showSpots {
                Circle().stroke(.white, lineWidth: 2)
                    .shadow(color: .black.opacity(0.7), radius: 2)
            }
        }
        .foregroundStyle(.white)
        .frame(width: 33, height: 33).contentShape(Circle())
    }

    private func name(_ id: Int) -> String {
        [tr("Empty"), tr("Cranberry bauble"), tr("Blue bauble"), tr("Honey bauble"), tr("Pearl bauble"),
         tr("Cranberry pinecone"), tr("Blue pinecone"), tr("Gold bell"), tr("Ivory bell"),
         tr("Red bow"), tr("Blue bow"), tr("Gold star"), tr("Ivory snowflake")][id]
    }

    private var palette: some View {
        Grid(horizontalSpacing: 8, verticalSpacing: 8) {
            ForEach(0..<3) { row in
                GridRow {
                    ForEach(1..<5) { column in
                        let id = row * 4 + column
                        let active = draft.ornaments[selected] == id
                        Button {
                            showSpots = true
                            draft.place(id, at: selected)
                        } label: {
                            if let image = TreeArtwork.ornaments[id - 1] {
                                Image(decorative: image, scale: 3)
                                    .resizable().frame(width: 28, height: 34)
                                    .frame(width: 50, height: 46)
                                    .background(Color.well, in: .rect(cornerRadius: 8))
                                    .overlay {
                                        if active {
                                            RoundedRectangle(cornerRadius: 8).strokeBorder(Color.accent, lineWidth: 2)
                                        }
                                    }
                                    .contentShape(Rectangle())
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(name(id))
                        .accessibilityHint(tr("Place at spot {0}.", selected + 1))
                        .accessibilityAddTraits(active ? .isSelected : [])
                        .help(tr("Place {0} at spot {1}.", lower(name(id)), selected + 1))
                    }
                }
            }
        }
    }
}
