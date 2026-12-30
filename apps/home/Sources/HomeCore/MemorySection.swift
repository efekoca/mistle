import SwiftUI

extension Memory {
    var sentence: String {
        let three = balls == 3
        let time = switch light {
        case .morning: tr("morning")
        case .day: tr("afternoon")
        case .evening: tr("evening")
        case .night: tr("night")
        }
        return switch wind {
        case "Calm":
            three ? tr("Three snowballs met in the still {0} air.", time)
                  : tr("Two snowballs met in the still {0} air.", time)
        case "Breeze":
            three ? tr("Three snowballs met in the {0} breeze.", time)
                  : tr("Two snowballs met in the {0} breeze.", time)
        case "Windy":
            three ? tr("Three snowballs met in the {0} wind.", time)
                  : tr("Two snowballs met in the {0} wind.", time)
        case "Blizzard":
            three ? tr("Three snowballs met in the {0} flurries.", time)
                  : tr("Two snowballs met in the {0} flurries.", time)
        default:
            three ? tr("Three snowballs met in the {0} snow.", time)
                  : tr("Two snowballs met in the {0} snow.", time)
        }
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
        Card {
            HStack(spacing: 16) {
                MemoryPrint(memory: memory)
                VStack(alignment: .leading, spacing: 4) {
                    Heading(memory.kept ? tr("Kept Memory") : tr("New Memory"))
                    Text(memory.sentence).homeFont(12).frame(minHeight: 20)
                        .fixedSize(horizontal: false, vertical: true)
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) { actions }.fixedSize()
                        VStack(alignment: .leading, spacing: 8) { actions }
                    }
                    .padding(.top, 8)
                }
            }
            .onDisappear(perform: endPreview)
            .onChange(of: previewing) { _, now in
                if !now { trying = false }
            }
            .onChange(of: memory) { _, _ in
                confirming = false
                endPreview()
            }
            .alert(tr("Forget this memory?"), isPresented: $confirming) {
                Button(label: tr("Cancel"), role: .cancel) {}
                Button(label: tr("Forget"), role: .destructive) { forget() }
            } message: {
                Text(label: tr("This will permanently remove the memory you kept."))
            }
        }
    }

    @ViewBuilder private var actions: some View {
        if !memory.kept {
            Button(label: tr("Keep")) { send(.keepMemory) }
                .buttonStyle(HomeButton(primary: true))
                .accessibilityLabel(tr("Keep this memory"))
                .accessibilityHint(tr("Replaces any memory you kept before."))
        }
        Button(label: trying ? tr("End Preview") : tr("Try This Weather")) {
            if trying {
                endPreview()
            } else {
                trying = true
                send(.preview(density: memory.density, wind: memory.wind))
            }
        }
        .accessibilityHint(trying ? tr("Returns to your weather.") : tr("Previews {0} snow and the {1} wind preset.", lower(tr(memory.density)), tr(memory.wind)))
        Button(label: tr("Forget"), role: .destructive) {
            if memory.kept {
                confirming = true
            } else {
                forget()
            }
        }
        .accessibilityLabel(tr("Forget this memory"))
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

    private static let outfit = HomeArtwork.atlas("Snowman.png", width: 960, height: 576)

    var body: some View {
        Canvas { context, _ in
            context.fill(Path(ellipseIn: CGRect(x: -12, y: 78, width: 120, height: 36)),
                         with: .linearGradient(Gradient(colors: [.white, Color(rgb: 0xBFDFF4)]),
                                               startPoint: CGPoint(x: 48, y: 78), endPoint: CGPoint(x: 48, y: 88)))
            let three = memory.balls == 3
            let scale = CGFloat(three ? 0.35 : 0.43)
            context.withCGContext { cg in
                cg.translateBy(x: 48, y: 85)
                cg.scaleBy(x: scale, y: scale)
                try? PostcardScene.drawStack(in: cg, x: 0, ground: 0, radii: three ? [32, 24, 18] : [32, 24],
                                             style: memory.style, outfit: memory.style == .plain ? nil : Self.outfit)
            }
        }
        .frame(width: 96, height: 92)
        .background {
            if memory.light == .evening {
                LinearGradient(colors: [Color(rgb: 0x493E6A), sky, Color(rgb: 0xEDA989)],
                               startPoint: .top, endPoint: .bottomTrailing)
            } else {
                Rectangle().fill(sky.gradient)
            }
        }
        .clipShape(.rect(cornerRadius: 8))
        .accessibilityElement()
        .accessibilityLabel(memory.style == .plain ? tr("Plain snowman") : tr("Snowman in a {0}", lower(memory.style.title)))
    }
}
