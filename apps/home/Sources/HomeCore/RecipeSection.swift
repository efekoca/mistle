import AppKit
import SwiftUI

/// Shares the tree, scene and weather as a short code, and tries a pasted one before applying it.
struct RecipeSection: View {
    let code: String
    let trial: RecipeTrial?
    var gifts: TreeGifts?
    let send: (Command) -> Void
    @Environment(\.homeTextScale) private var textScale
    @State private var pasted = ""
    @State private var copyFailed = false

    private var pastedCode: String { pasted.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        Card(spacing: 4) {
            Heading(tr("Recipe"))
            if let trial {
                RecipeSummary(recipe: trial.recipe, gifts: gifts)
                HStack {
                    Spacer()
                    Button(label: tr("Cancel")) { send(.endPreview) }
                        .accessibilityHint(tr("Returns to your own weather."))
                    Button(label: tr("Apply")) {
                        pasted = ""
                        send(.applyRecipe(trial.code))
                    }
                    .buttonStyle(HomeButton(primary: true))
                    .keyboardShortcut(.defaultAction)
                    .accessibilityHint(tr("Replaces your tree, scene and weather with this recipe."))
                }
            } else {
                recipeRow(tr("Your Recipe")) {
                    Text(code).fontWeight(.medium).kerning(0.2).textSelection(.enabled)
                } action: {
                    Button {
                        let pasteboard = NSPasteboard.general
                        pasteboard.clearContents()
                        copyFailed = !pasteboard.setString(code, forType: .string)
                    } label: {
                        HStack(spacing: 8) {
                            HomeIcon("copy", 16)
                            Text(label: tr("Copy"))
                        }
                    }
                    .accessibilityLabel(tr("Copy your recipe code"))
                }
                if copyFailed { Note(tr("Couldn’t copy the recipe code.")).padding(.bottom, 10) }
                recipeRow(tr("Try a Recipe")) {
                    TextField(tr("Try a Recipe"), text: $pasted,
                              prompt: Text(verbatim: "MIST-XXXX-XXXX-XXXX-XXXX").foregroundColor(.soft))
                        .labelsHidden().textFieldStyle(.plain)
                        .padding(.horizontal, 12).frame(minHeight: 32)
                        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color.edge).allowsHitTesting(false))
                        .onSubmit(tryPasted)
                } action: {
                    Button(label: tr("Try"), action: tryPasted)
                        .disabled(pastedCode.isEmpty)
                        .accessibilityHint(tr("Shows the recipe’s weather without saving anything."))
                }
                .topRule().padding(.top, -4)
            }
            Note(trial == nil
                ? tr("A recipe carries your tree, scene and weather. Trying one changes nothing until you apply it.")
                : tr("Your desktop shows this recipe’s weather. Its tree and scene change when you apply it."))
        }
    }

    private func recipeRow(_ label: String, @ViewBuilder value: () -> some View,
                           @ViewBuilder action: () -> some View) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                Text(label).homeFont(13).frame(minWidth: 84, alignment: .leading)
                value().frame(minWidth: 210, maxWidth: .infinity, alignment: .leading)
                action().frame(minWidth: 80 * textScale).fixedSize(horizontal: true, vertical: false)
            }
            VStack(alignment: .leading, spacing: 8) {
                Text(label).homeFont(13)
                value()
                action()
            }
            .padding(.vertical, 8)
        }
        .buttonStyle(HomeButton(wide: true))
        .homeFont(12).monospacedDigit()
        .frame(minHeight: 48)
    }

    nonisolated static func previewCode(_ text: String) -> String {
        // At most 20 symbols including MIST. Keep one extra so the agent rejects a longer code.
        let symbols = text.unicodeScalars.lazy.filter { !$0.properties.isWhitespace && $0 != "-" }
        return String(String.UnicodeScalarView(symbols.prefix(21)))
    }

    private func tryPasted() {
        guard !pastedCode.isEmpty else { return }
        send(.previewRecipe(Self.previewCode(pastedCode)))
    }
}

private struct RecipeSummary: View {
    let recipe: Recipe
    let gifts: TreeGifts?

    var body: some View {
        HStack(spacing: 12) {
            TreePicture(tree: recipe.tree, gifts: gifts, scale: 0.26)
                .opacity(recipe.tree.enabled ? 1 : 0.35)
                .frame(width: 56, height: 64)
                .background { WinterSky() }
                .clipShape(.rect(cornerRadius: 8))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(WinterScene(rawValue: recipe.scene)?.title ?? recipe.scene)
                    .font(.headline)
                Text(label: tr("{0}, {1}", tr(recipe.density), recipe.windResting ? tr("Resting breeze") : tr(recipe.wind)))
                Text(details)
                    .foregroundStyle(Color.soft)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private var details: String {
        let tree = recipe.tree.enabled ? tr("Tree shown") : tr("Tree hidden")
        return tr("{0}, {1} snowman, {2} flakes", tree, recipe.snowmanStyle.title, recipe.flakeMode.title)
    }
}
