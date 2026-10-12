import Foundation

// Ask's pure rules: what the empty bar offers, how a cited line is shown and what the disclosure line
// says. Foundation only, so scripts/test-ask-logic.sh can run them on the Mac.

/// The line under the answer about where the question went.
struct AskDisclosure: Equatable {
    let text: String
    /// True when the question and the lines it reads leave the device: drawn in pink, as a warning.
    /// False is drawn dim.
    let leavesDevice: Bool
}

enum AskRules {
    /// The questions offered while the field is empty and nothing has been asked.
    static let suggestions = ["What was decided?", "What do I owe?", "What was left open?"]

    /// Suggestions show only on an idle bar with an empty field.
    static func showsSuggestions(isIdle: Bool, draft: String) -> Bool {
        isIdle && draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// A cited line for a chip: whitespace and line breaks collapsed, in curly quotes. The chip cuts it
    /// to one line with an ellipsis. Empty when the line has no text.
    static func quote(_ line: String) -> String {
        let words = line.split(whereSeparator: { $0.isWhitespace || $0.isNewline }).joined(separator: " ")
        return words.isEmpty ? "" : "\u{201C}\(words)\u{201D}"
    }

    private static let cloudProviders: [String: String] = [
        "claude": "Claude",
        "groq": "Groq",
        "openrouter": "OpenRouter",
        "openai": "OpenAI",
        "custom-openai": "your OpenAI-compatible server",
    ]

    /// Providers that run on the device (Built-in AI) or on the person's own machine (Ollama).
    private static let onDeviceProviders: Set<String> = ["builtin-ai", "ollama"]

    /// What to tell the person about where the question went. Ask answers with the model configured for
    /// outcomes. A cloud provider gets the question and the lines it reads, said up front. An on-device
    /// model is said once there is an answer ("Answered ..."). Nil when the provider is not known.
    static func disclosure(provider: String?, device: String, answered: Bool) -> AskDisclosure? {
        guard let provider else { return nil }
        if let name = cloudProviders[provider] {
            return AskDisclosure(text: "\(name) answers this. Your question and the lines it reads leave this \(device).", leavesDevice: true)
        }
        if onDeviceProviders.contains(provider), answered {
            return AskDisclosure(text: "Answered on this \(device). Nothing was sent.", leavesDevice: false)
        }
        return nil
    }
}
