import SwiftUI

extension Color {
    init(rgb: Int) {
        self.init(.sRGB, red: Double(rgb >> 16) / 255, green: Double(rgb >> 8 & 255) / 255,
                  blue: Double(rgb & 255) / 255)
    }

    private static func pair(_ light: Int, _ dark: Int, alpha: (Double, Double) = (1, 1)) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let night = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return NSColor(Color(rgb: night ? dark : light)).withAlphaComponent(night ? alpha.1 : alpha.0)
        })
    }

    static let canvas = pair(0xF1F4F9, 0x122135)
    static let card = pair(0xFFFFFF, 0x203146)
    static let ink = pair(0x081F38, 0xF3F9FF)
    static let soft = pair(0x3F5F7C, 0xADCADF)
    static let accent = pair(0x4364CD, 0x8FA8FC)
    static let onAccent = pair(0xFFFFFF, 0x081F38)
    static let well = pair(0xEFF5F9, 0x304257)
    static let track = pair(0x6C89A3, 0x677E93)
    static let activeTrack = pair(0x4364CD, 0x5479FA)
    static let headerTint = pair(0xEEF2FE, 0x253858)
    static let hair = pair(0x081F38, 0xADCADF, alpha: (0.10, 0.14))
    static let edge = pair(0x081F38, 0xADCADF, alpha: (0.16, 0.23))
    static let shade = pair(0x081F38, 0x000610)
    static let removal = pair(0xA83355, 0xF39FB4)
    static let resumeTime = pair(0x4364CD, 0xFFE49A)
}

struct HomeIcon: View {
    let name: String
    var width: CGFloat
    var height: CGFloat
    var template: Bool
    @Environment(\.displayScale) private var displayScale

    init(_ name: String, _ width: CGFloat = 18, _ height: CGFloat? = nil, template: Bool = true) {
        self.name = name
        self.width = width
        self.height = height ?? width
        self.template = template
    }

    private static let cache = NSCache<NSURL, NSImage>()

    static func image(_ name: String, scale: Int) -> NSImage? {
        guard let url = Bundle.module.url(forResource: "\(name)@\(scale)x", withExtension: "png") else { return nil }
        if let image = cache.object(forKey: url as NSURL) { return image }
        guard let image = NSImage(contentsOf: url) else { return nil }
        cache.setObject(image, forKey: url as NSURL)
        return image
    }

    var body: some View {
        if let image = Self.image(name, scale: min(3, max(1, Int(displayScale.rounded(.up))))) {
            Image(nsImage: image)
                .renderingMode(template ? .template : .original)
                .resizable().interpolation(.high).scaledToFit()
                .frame(width: width, height: height)
                .accessibilityHidden(true)
        }
    }
}

struct EolinMark: View {
    let size: CGFloat
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HomeIcon(scheme == .dark ? "eolin-on-dark" : "eolin-on-light", size, template: false)
    }
}

extension EnvironmentValues {
    // macOS can provide a larger preferred body font without scaling fixed point sizes.
    @Entry var homeTextScale = NSFont.preferredFont(forTextStyle: .body).pointSize / 13
}

// SwiftUI gives literal labels the app's language for shaping (notably the Turkish i).
// Keep that typography when passing translated strings verbatim.
extension Text {
    init(label: String) {
        self = Text(verbatim: label).typesettingLanguage(Language.spoken.locale.language)
    }
}

extension Toggle where Label == Text {
    init(label: String, isOn: Binding<Bool>) {
        self.init(isOn: isOn) { Text(label: label) }
    }
}

extension Button where Label == Text {
    @MainActor init(label: String, role: ButtonRole? = nil, action: @escaping () -> Void) {
        self.init(role: role, action: { action() }) { Text(label: label) }
    }
}

private struct HomeFont: ViewModifier {
    @Environment(\.homeTextScale) private var scale
    let size: CGFloat
    let weight: Font.Weight

    func body(content: Content) -> some View {
        content.font(.system(size: size * scale, weight: weight))
    }
}

extension View {
    func homeFont(_ size: CGFloat, _ weight: Font.Weight = .regular) -> some View {
        modifier(HomeFont(size: size, weight: weight))
    }

    func homeStyle() -> some View {
        homeFont(13)
            .foregroundStyle(Color.ink)
            .tint(Color.accent)
            .buttonStyle(HomeButton())
            .toggleStyle(HomeSwitch())
            .background(Color.canvas)
    }

    func topRule(_ visible: Bool = true) -> some View {
        overlay(alignment: .top) {
            if visible { Color.hair.frame(height: 1).allowsHitTesting(false) }
        }
    }

    func raisedCard() -> some View {
        let shape = RoundedRectangle(cornerRadius: 12)
        return background {
            shape.fill(Color.card)
                .shadow(color: Color.shade.opacity(0.07), radius: 1, y: 1)
                .overlay(shape.stroke(Color.hair, lineWidth: 1))
        }
    }

    func headerWash(from color: Color = .headerTint) -> some View {
        background(LinearGradient(colors: [color, .card], startPoint: .topLeading, endPoint: .bottomTrailing))
    }
}

struct Card<Content: View>: View {
    var spacing: CGFloat = 8
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .raisedCard()
    }
}

struct Heading: View {
    let title: String
    init(_ title: String) { self.title = title }

    var body: some View {
        Text(title).homeFont(15, .semibold).kerning(-0.2)
            .frame(minHeight: 20)
            .accessibilityAddTraits(.isHeader)
    }
}

struct Note: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).homeFont(11).foregroundStyle(Color.soft)
            .lineSpacing(2).padding(.vertical, 1)
            .fixedSize(horizontal: false, vertical: true)
    }
}

struct AdaptiveRow<Label: View, Actions: View>: View {
    @ViewBuilder var label: Label
    @ViewBuilder var actions: Actions

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 0) {
                label
                Spacer(minLength: 8)
                actions
            }
            VStack(alignment: .leading, spacing: 8) {
                label
                actions
            }
        }
    }
}

struct HomeButton: ButtonStyle {
    var primary = false
    var wide = false
    var height: CGFloat = 32
    var radius: CGFloat = 8
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius)
        let foreground: Color = configuration.role == .destructive ? .removal : (primary ? .onAccent : .ink)
        return configuration.label
            .homeFont(12, primary ? .semibold : .medium)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(enabled ? foreground : Color.soft)
            .padding(.horizontal, 12)
            .padding(.vertical, 4)
            .frame(maxWidth: wide ? .infinity : nil, minHeight: height)
            .background {
                shape.fill(primary && enabled ? Color.accent : Color.card)
                    .shadow(color: Color.shade.opacity(primary ? 0.1 : 0.05), radius: 1, y: 1)
                    .overlay(shape.strokeBorder(primary || radius == 12 ? Color.hair : Color.edge))
            }
            .contentShape(shape)
            .opacity(enabled ? (configuration.isPressed ? 0.7 : 1) : 0.54)
    }
}

struct SettingsLink: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Text(title)
                HomeIcon("link", 14)
            }
            .foregroundStyle(Color.accent)
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

struct PressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.7 : 1)
    }
}

private struct HomeSwitch: ToggleStyle {
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 0) {
                configuration.label.multilineTextAlignment(.leading)
                Spacer(minLength: 8)
                Capsule()
                    .fill(configuration.isOn ? Color.activeTrack : Color.track)
                    .overlay(Capsule().strokeBorder(Color.hair))
                    .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                        Circle().fill(.white).frame(width: 16, height: 16)
                            .shadow(color: Color.shade.opacity(0.23), radius: 1, y: 1)
                            .padding(2)
                    }
                    .frame(width: 36, height: 20)
                    .opacity(enabled ? 1 : 0.54)
            }
            .frame(minHeight: 28)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .accessibilityRepresentation {
            // The native switch style has no place on the screen before macOS 26.
            Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.button)
        }
    }
}
