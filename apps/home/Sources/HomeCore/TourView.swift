// Short, non-blocking first-run tour shown inline at the top of Settings. Completion is stored in
// Home's own defaults rather than the agent's settings.

import Foundation
import SwiftUI

/// Remembers whether Home's first-run tour has been completed or skipped in Home's own defaults.
@MainActor
public struct TourStore {
    public static let key = "firstRunTourCompleted"
    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    public var completed: Bool {
        defaults.bool(forKey: Self.key)
    }

    public func markCompleted() {
        defaults.set(true, forKey: Self.key)
    }

    public func shouldShowOnLaunch(arguments: [String] = CommandLine.arguments) -> Bool {
        arguments.contains("--tour") || !completed
    }
}

public struct TourView: View {
    public static let count = 4
    private static let catPage = 2

    private struct Step {
        let title: String
        let text: String
    }

    private var step: Step {
        switch page {
        case 0:
            Step(title: tr("Snow on Your Desktop"),
                 text: tr("Snow falls over your desktop and settles on your windows, the Dock and the bottom of the screen. Clicks go straight through it. Brush it away with the pointer, or pause it from the menu bar."))
        case 1:
            Step(title: tr("Make and Stack Snowballs"),
                 text: tr("Choose Make a Snowball in the Objects tab or in the menu bar. Roll it through the snow to make it grow, then drop one onto another to build a snowman. Lift the top ball to take it apart."))
        case Self.catPage:
            if let name = cat?.name {
                Step(title: tr("Meet {0}", name),
                     text: tr("{0} walks along your screen and the Dock, naps and chases snowballs. Click to pet, or drag to carry your cat onto a window.", name))
            } else {
                Step(title: tr("Meet the Cat"),
                     text: cat == nil
                         ? tr("The cat walks along your screen and the Dock, naps and chases snowballs. Click to pet, or drag to carry your cat onto a window.")
                         : tr("the Cat walks along your screen and the Dock, naps and chases snowballs. Click to pet, or drag to carry your cat onto a window."))
            }
        default:
            Step(title: tr("Hesper, the Snowplow and Your Tree"),
                 text: tr("Hesper stops by while you’re away from the keyboard and leaves when you’re back. The snowplow clears the snow. You’ll find both in the Objects tab, next to a Christmas tree to decorate."))
        }
    }

    struct Cat {
        let name: String?
        let shown: Bool
        let show: () -> Void

        var buttonTitle: String {
            if let name { return shown ? tr("{0} Is Here", name) : tr("Show {0}", name) }
            return shown ? tr("the Cat Is Here") : tr("Show the Cat")
        }
    }

    let cat: Cat?
    let canExploreObjects: Bool
    let finish: () -> Void
    let exploreObjects: (() -> Void)?
    @State private var page: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(
        startingAt page: Int = 0,
        cat: Cat? = nil,
        canExploreObjects: Bool = true,
        finish: @escaping () -> Void,
        exploreObjects: (() -> Void)? = nil
    ) {
        self.cat = cat
        self.canExploreObjects = canExploreObjects
        self.finish = finish
        self.exploreObjects = exploreObjects
        _page = State(initialValue: min(max(0, page), Self.count - 1))
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 10) {
                stepIcon
                    .foregroundStyle(.tint)
                Text(step.title)
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                Text(label: tr("{0} of {1}", page + 1, Self.count))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(Color.soft)
                    .accessibilityLabel(tr("Step {0} of {1}", page + 1, Self.count))
            }
            Text(step.text)
                .font(.callout)
                .foregroundStyle(Color.ink)
                .fixedSize(horizontal: false, vertical: true)
                .id(page)
                .transition(reduceMotion ? .identity : .opacity)
            navigationBar
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raisedCard()
        .focusSection()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("Welcome tour"))
        .accessibilityValue(tr("Step {0} of {1}, {2}", page + 1, Self.count, step.title))
    }

    @ViewBuilder
    private var stepIcon: some View {
        switch page {
        case 0: EolinIcon(sleeping: false, size: 22)
        case 1: SnowballStackIcon(size: 22)
        case Self.catPage: HomeIcon("tile-cat", 32, 24, template: false)
        default: LanternIcon(size: 22)
        }
    }

    private var navigationBar: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                skipButton
                Spacer(minLength: 8)
                stepButtons
            }
            VStack(alignment: .trailing, spacing: 8) {
                HStack {
                    skipButton
                    Spacer()
                }
                HStack(spacing: 8) {
                    stepButtons
                }
            }
        }
        .controlSize(.small)
        .padding(.top, 2)
    }

    private var skipButton: some View {
        Button(label: tr("Skip Tour"), action: finish)
            .buttonStyle(.borderless)
            .foregroundStyle(Color.soft)
            .keyboardShortcut(.cancelAction)
            .accessibilityHint(tr("Dismisses the tour and keeps settings open."))
    }

    @ViewBuilder
    private var stepButtons: some View {
        if page > 0 {
            Button(label: tr("Back")) { go(-1) }
                .accessibilityHint(tr("Shows step {0} of {1}.", page, Self.count))
        }
        if page == Self.catPage, let cat {
            Button(label: cat.buttonTitle, action: cat.show)
                .layoutPriority(-1)
                .disabled(cat.shown)
                .accessibilityHint(tr("Turns on the desktop cat."))
        }
        if page < Self.count - 1 {
            Button(label: tr("Continue")) { go(1) }
                .buttonStyle(HomeButton(primary: true))
                .keyboardShortcut(.defaultAction)
                .accessibilityHint(tr("Shows step {0} of {1}.", page + 2, Self.count))
        } else {
            if canExploreObjects, let exploreObjects {
                Button(label: tr("Explore Objects"), action: exploreObjects)
                    .accessibilityHint(tr("Opens the Objects tab and finishes the tour."))
            }
            Button(label: tr("Done"), action: finish)
                .buttonStyle(HomeButton(primary: true))
                .keyboardShortcut(.defaultAction)
                .accessibilityHint(tr("Finishes the tour and keeps settings open."))
        }
    }

    private func go(_ step: Int) {
        let next = min(max(0, page + step), Self.count - 1)
        if reduceMotion {
            page = next
        } else {
            withAnimation(.easeInOut(duration: 0.18)) { page = next }
        }
    }
}
