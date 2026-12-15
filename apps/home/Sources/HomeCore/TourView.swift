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
    public static let count = 3

    private struct Step {
        let title: String
        let text: String
    }

    private static let steps: [Step] = [
        Step(
            title: "Snow on Your Desktop",
            text: "Snow falls over your desktop and settles on windows, the Dock, and the bottom of the screen—without asking for permissions or catching clicks. Drag a window to carry its snow, brush piles with the pointer, or pause effects from Eolin in the menu bar."
        ),
        Step(
            title: "Make and Stack Snowballs",
            text: "Choose Make a Snowball in the Objects tab—or from Eolin in the menu bar—to drop one along the bottom of your screen. Roll it through snow to grow it, then drop one snowball onto another to build a snowman. Lift the top ball to take them apart."
        ),
        Step(
            title: "Hesper and the Snowplow",
            text: "Hesper stops by now and then while you’re idle and slips away as soon as you’re back. Invite Hesper any time, run the Snowplow, or decorate your Christmas Tree in the Objects tab below—or from Eolin in the menu bar. Neither one catches your clicks."
        ),
    ]

    let canExploreObjects: Bool
    let finish: () -> Void
    let exploreObjects: (() -> Void)?
    @State private var page: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(
        startingAt page: Int = 0,
        canExploreObjects: Bool = true,
        finish: @escaping () -> Void,
        exploreObjects: (() -> Void)? = nil
    ) {
        self.canExploreObjects = canExploreObjects
        self.finish = finish
        self.exploreObjects = exploreObjects
        _page = State(initialValue: min(max(0, page), Self.count - 1))
    }

    private var step: Step { Self.steps[page] }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 10) {
                stepIcon
                    .foregroundStyle(.tint)
                Text(step.title)
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                Text("\(page + 1) of \(Self.count)")
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Step \(page + 1) of \(Self.count)")
            }
            Text(step.text)
                .font(.callout)
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .id(page)
                .transition(reduceMotion ? .identity : .opacity)
            navigationBar
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(.separator.opacity(0.6)))
        .focusSection()
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Welcome tour")
        .accessibilityValue("Step \(page + 1) of \(Self.count), \(step.title)")
    }

    @ViewBuilder
    private var stepIcon: some View {
        switch page {
        case 0: EolinIcon(sleeping: false, size: 22)
        case 1: SnowballStackIcon(size: 22)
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
        Button("Skip Tour", action: finish)
            .buttonStyle(.borderless)
            .foregroundStyle(.secondary)
            .keyboardShortcut(.cancelAction)
            .accessibilityHint("Dismisses the tour and keeps settings open.")
    }

    @ViewBuilder
    private var stepButtons: some View {
        if page > 0 {
            Button("Back") { go(-1) }
                .accessibilityHint("Shows step \(page) of \(Self.count).")
        }
        if page < Self.count - 1 {
            Button("Continue") { go(1) }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .accessibilityHint("Shows step \(page + 2) of \(Self.count).")
        } else {
            if canExploreObjects, let exploreObjects {
                Button("Explore Objects", action: exploreObjects)
                    .accessibilityHint("Opens the Objects tab and finishes the tour.")
            }
            Button("Done", action: finish)
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .accessibilityHint("Finishes the tour and keeps settings open.")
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
