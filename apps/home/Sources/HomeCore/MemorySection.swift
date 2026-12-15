import SwiftUI

extension Memory {
    var sentence: String {
        let count = balls == 3 ? "Three" : "Two"
        let time = switch light {
        case .morning: "morning"
        case .day: "afternoon"
        case .evening: "evening"
        case .night: "night"
        }
        let weather = switch wind {
        case "Calm": "the still \(time) air"
        case "Breeze": "the \(time) breeze"
        case "Windy": "the \(time) wind"
        case "Blizzard": "the \(time) flurries"
        default: "the \(time) snow"
        }
        return "\(count) snowballs met in \(weather)."
    }
}

struct MemorySection: View {
    let memory: Memory
    /// The agent drops a preview when a weather choice is made elsewhere.
    var previewing = false
    let send: (Command) -> Void

    @State private var trying = false
    @State private var confirming = false

    var body: some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 12) {
                    MemoryPrint(memory: memory)
                    Text(memory.sentence)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ViewThatFits(in: .horizontal) {
                    HStack { actions }.fixedSize()
                    VStack(alignment: .leading) { actions }
                }
                .controlSize(.small)
            }
            .padding(.vertical, 4)
            .onDisappear(perform: endPreview)
            .onChange(of: previewing) { _, now in
                if !now { trying = false }
            }
            .onChange(of: memory) { _, _ in
                confirming = false
                endPreview()
            }
            .alert("Forget this memory?", isPresented: $confirming) {
                Button("Cancel", role: .cancel) {}
                Button("Forget", role: .destructive) { forget() }
            } message: {
                Text("This will permanently remove the memory you kept.")
            }
        } header: {
            Text(memory.kept ? "Kept Memory" : "New Memory")
        }
    }

    @ViewBuilder private var actions: some View {
        if !memory.kept {
            Button("Keep") { send(.keepMemory) }
                .accessibilityLabel("Keep this memory")
                .accessibilityHint("Replaces any memory you kept before.")
        }
        Button(trying ? "End Preview" : "Try This Weather") {
            if trying {
                endPreview()
            } else {
                trying = true
                send(.preview(density: memory.density, wind: memory.wind))
            }
        }
        .accessibilityHint(trying ? "Returns to your weather." : "Previews \(memory.density.lowercased()) snow and the \(memory.wind) wind preset.")
        Button("Forget", role: .destructive) {
            if memory.kept {
                confirming = true
            } else {
                forget()
            }
        }
        .accessibilityLabel("Forget this memory")
    }

    private func forget() {
        endPreview()
        send(.forgetMemory)
    }

    private func endPreview() {
        guard trying else { return }
        trying = false
        send(.endPreview)
    }
}

private struct MemoryPrint: View {
    let memory: Memory

    private var sky: Color {
        switch memory.light {
        case .morning: Color(red: 0.57, green: 0.67, blue: 0.81)
        case .day: Color(red: 0.26, green: 0.58, blue: 0.77)
        case .evening: Color(red: 0.47, green: 0.36, blue: 0.58)
        case .night: Color(red: 0.10, green: 0.19, blue: 0.34)
        }
    }

    var body: some View {
        Canvas { context, _ in
            func oval(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ color: Color) {
                context.fill(Path(ellipseIn: CGRect(x: x, y: y, width: w, height: h)), with: .color(color))
            }
            func strip(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ color: Color) {
                context.fill(Path(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerRadius: 2), with: .color(color))
            }
            let ink = Color(red: 0.13, green: 0.19, blue: 0.27)
            let ice = Color(red: 0.75, green: 0.86, blue: 0.96)
            let scarf = memory.style == .beanie ? Color.blue : Color(red: 0.77, green: 0.21, blue: 0.22)
            for (x, y) in [(9, 12), (55, 8), (49, 23), (16, 31), (57, 42), (6, 38)] {
                oval(CGFloat(x), CGFloat(y), 2, 2, .white.opacity(0.85))
            }
            oval(-7, 49, 80, 20, ice)
            oval(16, 51, 34, 5, sky.opacity(0.35))
            func ball(_ x: CGFloat, _ y: CGFloat, _ size: CGFloat) {
                oval(x, y, size, size, ice)
                oval(x, y, size - 2, size - 2, .white)
            }
            if memory.balls == 3 {
                ball(21, 32, 22)
                ball(23, 22, 18)
            } else {
                ball(19, 28, 26)
            }
            let y: CGFloat = memory.balls == 3 ? 9 : 16
            ball(23, y, 18)
            if memory.style != .plain {
                strip(23, y + 15, 18, 4, scarf)
                strip(24, y + 17, 4, 9, scarf)
                oval(29, y + 8, 2, 2, ink)
                oval(36, y + 8, 2, 2, ink)
                oval(33, y + 11, 6, 2, .orange)
                if memory.style == .topHat {
                    strip(25, y - 7, 14, 11, ink)
                    strip(25, y - 7, 14, 2, .white)
                    strip(25, y, 14, 3, scarf)
                    strip(21, y + 3, 22, 3, ink)
                } else {
                    oval(23, y - 3, 18, 10, scarf)
                    strip(22, y + 3, 20, 4, .cyan)
                    oval(29, y - 8, 6, 6, .white)
                }
            }
        }
        .frame(width: 64, height: 58)
        .background(sky.gradient)
        .clipShape(RoundedRectangle(cornerRadius: 9))
        .accessibilityElement()
        .accessibilityLabel(memory.style == .plain ? "Plain snowman" : "Snowman in a \(memory.style.title.lowercased())")
    }
}
