import AppKit
import SwiftUI

/// Shares the tree, scene and weather as a short code, and tries a pasted one before applying it.
struct RecipeSection: View {
    let code: String
    let trial: RecipeTrial?
    let send: (Command) -> Void
    @State private var pasted = ""

    private var pastedCode: String { pasted.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        Section {
            if let trial {
                RecipeSummary(recipe: trial.recipe)
                HStack {
                    Spacer()
                    Button("Cancel") { send(.endPreview) }
                        .accessibilityHint("Returns to your own weather.")
                    Button("Apply") {
                        pasted = ""
                        send(.applyRecipe(trial.code))
                    }
                    .keyboardShortcut(.defaultAction)
                    .accessibilityHint("Replaces your tree, scene and weather with this recipe.")
                }
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Your Recipe")
                    HStack {
                        Text(code)
                            .monospaced()
                            .textSelection(.enabled)
                            .fixedSize()
                        Spacer(minLength: 8)
                        Button("Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(code, forType: .string)
                        }
                        .controlSize(.small)
                        .accessibilityLabel("Copy your recipe code")
                    }
                }
                VStack(alignment: .leading, spacing: 6) {
                    Text("Try a Recipe")
                    HStack {
                        TextField("Try a Recipe", text: $pasted, prompt: Text(verbatim: "MIST-XXXX-XXXX-XXXX-XXXX"))
                            .labelsHidden()
                            .textFieldStyle(.roundedBorder)
                            .monospaced()
                            .onSubmit(tryPasted)
                        Button("Try", action: tryPasted)
                            .disabled(pastedCode.isEmpty)
                            .accessibilityHint("Shows the recipe’s weather without saving anything.")
                    }
                }
            }
        } header: {
            Text("Recipe")
        } footer: {
            Note(trial == nil
                ? "A recipe carries your tree, scene and weather. Trying one changes nothing until you apply it."
                : "Your desktop shows this recipe’s weather. Its tree and scene change when you apply it.")
        }
    }

    private func tryPasted() {
        guard !pastedCode.isEmpty else { return }
        send(.previewRecipe(pastedCode))
    }
}

private struct RecipeSummary: View {
    let recipe: Recipe

    var body: some View {
        HStack(spacing: 12) {
            TreePicture(tree: recipe.tree, scale: 0.26)
                .opacity(recipe.tree.enabled ? 1 : 0.35)
                .frame(width: 56, height: 64)
                .background { WinterSky() }
                .clipShape(.rect(cornerRadius: 8))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(WinterScene(rawValue: recipe.scene)?.title ?? recipe.scene)
                    .font(.headline)
                Text("\(recipe.density) · \(recipe.windResting ? "Resting breeze" : recipe.wind)")
                Text(details)
                    .foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private var details: String {
        let tree = recipe.tree.enabled ? "Tree shown" : "Tree hidden"
        return "\(tree) · \(recipe.snowmanStyle.title) snowman · \(recipe.flakeMode.title) flakes"
    }
}
