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

    /// The next size up or down, or nothing past the ends.
    func neighbor(of percent: Int, up: Bool) -> Int? {
        let next = percent + (up ? Self.step : -Self.step)
        return sizes.contains(next) ? next : nil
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
        // The keys arrive outside a drag. They move by a part of the slider, which may be less than a step or several.
        let here = scale.place(of: saved)
        return place == here ? nil : scale.neighbor(of: saved, up: place > here)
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
                // Before macOS 27 a key starts and ends a drag of its own.
                let dragging = editing && NSApp.currentEvent?.type != .keyDown
                if let size = edit.editingChanged(dragging, on: scale, saved: saved) { send(size) }
            }
            .labelsHidden()
            .controlSize(.small)
            .accessibilityLabel(name)
            .accessibilityValue(tr("{0} percent", percent))
            .accessibilityAdjustableAction { way in
                if let size = scale.neighbor(of: saved, up: way == .increment) { send(size) }
            }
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
