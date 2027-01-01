import SwiftUI

/// Sizes along a slider from -1 to 1. 100% is in the middle, however far the sizes go to each side.
struct SizeScale {
    let sizes: ClosedRange<Int>
    static let step = 5

    private func span(_ place: Double) -> Double {
        Double(place < 0 ? 100 - sizes.lowerBound : sizes.upperBound - 100)
    }

    func place(of percent: Int) -> Double {
        let off = Double(percent - 100)
        return off / span(off)
    }

    func percent(at place: Double) -> Int {
        100 + Self.step * Int((place * span(place) / Double(Self.step)).rounded())
    }
}

/// The place of a slider while it is dragged. Its size is sent once, on release.
struct SizeEdit {
    private(set) var draft: Double?

    mutating func set(_ place: Double, on scale: SizeScale, saved: Int) -> Int? {
        guard draft == nil else {
            draft = place
            return nil
        }
        // Keyboard and accessibility adjustments arrive outside a drag, and may be less than a step.
        let way = place < scale.place(of: saved) ? -SizeScale.step : SizeScale.step
        let percent = scale.percent(at: place)
        let next = percent == saved ? saved + way : percent
        return place == scale.place(of: saved) || !scale.sizes.contains(next) ? nil : next
    }

    mutating func editingChanged(_ editing: Bool, on scale: SizeScale, saved: Int) -> Int? {
        if editing {
            draft = scale.place(of: saved)
            return nil
        }
        defer { draft = nil }
        let percent = draft.map(scale.percent)
        return percent == saved ? nil : percent
    }
}

struct SizeRow: View {
    let saved: Int
    let scale: SizeScale
    let name: String
    let help: String
    let reset: (label: String, help: String)
    @Binding var edit: SizeEdit
    let send: (Int) -> Void

    private var percent: Int { edit.draft.map(scale.percent) ?? saved }

    var body: some View {
        HStack {
            Text(label: tr("Size"))
            Slider(value: Binding(
                get: { edit.draft ?? scale.place(of: saved) },
                set: { place in
                    if let size = edit.set(place, on: scale, saved: saved) { send(size) }
                }
            ), in: -1...1) { editing in
                if let size = edit.editingChanged(editing, on: scale, saved: saved) { send(size) }
            }
            .labelsHidden()
            .controlSize(.small)
            .accessibilityLabel(name)
            .accessibilityValue(tr("{0} percent", percent))
            .help(help)
            Text(label: tr("{0}%", percent)).homeFont(12).monospacedDigit().frame(minWidth: 36, alignment: .trailing)
                .accessibilityHidden(true)
            Button {
                send(100)
            } label: {
                HomeIcon("revert", 16).frame(width: 28, height: 28)
            }
            .buttonStyle(.plain)
            .disabled(percent == 100)
            .accessibilityLabel(reset.label)
            .help(reset.help)
        }
    }
}
