import SwiftUI

struct ChoiceRow<Choice: Hashable>: View {
    let label: String
    let choices: [Choice]
    let title: (Choice) -> String
    var swatch: ((Choice) -> Color)?
    @Binding var selection: Choice
    @Environment(\.homeTextScale) private var scale
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        let picker = Segments(label: label, choices: choices, title: title, swatch: swatch, selection: $selection)
        let caption = Text(label).accessibilityHidden(true)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 0) {
                caption
                Spacer(minLength: 8)
                picker.frame(minWidth: 248 * scale).fixedSize(horizontal: true, vertical: false)
            }
            VStack(alignment: .leading, spacing: 8) {
                caption
                picker
            }
        }
        .compositingGroup()
        .opacity(enabled ? 1 : 0.54)
    }
}

enum SegmentKind {
    case text, density, wind, tabs

    var height: CGFloat {
        switch self {
        case .text: 28
        case .tabs: 36
        case .density, .wind: 44
        }
    }

    func weights(count: Int) -> [CGFloat] {
        switch self {
        case .density where count == 5: [72, 44, 72, 52, 84]
        case .tabs where count == 4: [92, 104, 124, 108]
        default: Array(repeating: 1, count: count)
        }
    }
}

struct Segments<Choice: Hashable>: View {
    let label: String
    let choices: [Choice]
    let title: (Choice) -> String
    var swatch: ((Choice) -> Color)?
    var kind = SegmentKind.text
    var icon: ((Choice) -> String)?
    var spokenTitle: ((Choice) -> String)?
    /// For a place where the background is hard to see, so the choices don't seem to float.
    var outlined = false
    @Binding var selection: Choice
    @FocusState private var focused: Bool

    var body: some View {
        let background: Color = kind == .tabs ? .canvas : .well
        let shape = RoundedRectangle(cornerRadius: 12)
        ViewThatFits(in: .horizontal) {
            columns()
            if kind == .density { columns(splitWords: true) }
        }
        .background {
            // Keep one native radio group for keyboard navigation and VoiceOver.
            // The buttons above it provide the larger, individually sized click targets.
            Picker(label, selection: $selection) {
                ForEach(choices, id: \.self) { choice in
                    Text(title(choice)).accessibilityLabel((spokenTitle ?? title)(choice)).tag(choice)
                }
            }
            .labelsHidden()
            .accessibilityLabel(label)
            .pickerStyle(.segmented)
            .controlSize(.small)
            .focused($focused)
            .frame(minWidth: 0, maxWidth: .infinity)
            .clipped()
            .overlay(background.accessibilityHidden(true))
        }
        .padding(4)
        .background(background, in: shape)
        .overlay {
            if outlined { shape.strokeBorder(Color.edge).allowsHitTesting(false) }
            if focused { shape.stroke(Color.accent, lineWidth: 2).padding(-2).allowsHitTesting(false) }
        }
    }

    private func columns(splitWords: Bool = false) -> some View {
        SegmentColumns(kind: kind) {
            ForEach(choices.indices, id: \.self) { index in
                let text = title(choices[index])
                segment(index, text: splitWords ? text.replacingOccurrences(of: " ", with: "\n") : text)
            }
        }
    }

    private func segment(_ index: Int, text: String) -> some View {
        let choice = choices[index]
        let active = choice == selection
        return Button { selection = choice } label: {
            Group {
                if kind == .tabs {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) {
                            if let icon { HomeIcon(icon(choice)) }
                            Text(text)
                        }
                        VStack(spacing: 4) {
                            if let icon { HomeIcon(icon(choice)) }
                            Text(text)
                        }
                    }
                } else {
                    VStack(spacing: 4) {
                        if let swatch {
                            Circle().fill(swatch(choice))
                                .overlay(Circle().strokeBorder(active ? Color.onAccent : Color.soft.opacity(0.55)))
                                .frame(width: 14, height: 14)
                        } else if kind == .density || kind == .wind {
                            HomeIcon("\(kind == .density ? "d" : "w")\(index)", 28, 16)
                                .foregroundStyle(active ? Color.onAccent : .soft)
                        }
                        Text(text)
                    }
                }
            }
            .homeFont(kind == .tabs ? 12 : 11, active ? .semibold : .medium)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(active ? Color.onAccent : (kind == .tabs ? .soft : .ink))
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .segmentFill(active)
            .overlay(alignment: .leading) {
                if !active, kind != .tabs, index > 0, choices[index - 1] != selection {
                    Color.edge.frame(width: 1, height: kind == .text ? 12 : 20)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .accessibilityHidden(true)
    }
}

extension View {
    func segmentFill(_ active: Bool) -> some View {
        background {
            if active {
                RoundedRectangle(cornerRadius: 8).fill(Color.accent)
                    .shadow(color: Color.shade.opacity(0.12), radius: 1, y: 1)
            }
        }
    }
}

private struct SegmentColumns: Layout {
    let kind: SegmentKind

    private func widths(_ width: CGFloat, _ subviews: Subviews) -> [CGFloat] {
        let weights = kind.weights(count: subviews.count)
        let total = weights.reduce(0, +)
        let columns = weights.map { width * $0 / total }
        guard kind != .tabs else { return columns }
        let labels = subviews.map { $0.sizeThatFits(.unspecified).width + 4 }
        let spare = width - labels.reduce(0, +)
        guard spare >= 0, zip(columns, labels).contains(where: { $0 < $1 }) else { return columns }
        // Borrow room from shorter labels before wrapping a longer one.
        return labels.map { $0 + spare / CGFloat(labels.count) }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? subviews.reduce(0) {
            $0 + $1.sizeThatFits(.unspecified).width + 4
        }
        let columns = widths(width, subviews)
        let height = zip(subviews, columns).map { view, column in
            view.sizeThatFits(ProposedViewSize(width: column, height: nil)).height
        }.max() ?? 0
        return CGSize(width: width, height: max(kind.height, height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        for (view, width) in zip(subviews, widths(bounds.width, subviews)) {
            view.place(at: CGPoint(x: x, y: bounds.minY), anchor: .topLeading,
                       proposal: ProposedViewSize(width: width, height: bounds.height))
            x += width
        }
    }
}
