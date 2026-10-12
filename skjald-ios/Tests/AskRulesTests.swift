import Foundation

// Run: scripts/test-ask-logic.sh

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}

@main
struct Tests {
    static func main() {
        check(AskRules.suggestions == ["What was decided?", "What do I owe?", "What was left open?"], "suggestions")

        // Suggestions: idle bar, empty field.
        check(AskRules.showsSuggestions(isIdle: true, draft: ""), "idle and empty")
        check(AskRules.showsSuggestions(isIdle: true, draft: "  \n"), "blank counts as empty")
        check(!AskRules.showsSuggestions(isIdle: true, draft: "who"), "typing hides them")
        check(!AskRules.showsSuggestions(isIdle: false, draft: ""), "an answer or a question in flight hides them")

        // The cited line: curly quotes, one line.
        check(AskRules.quote("Så rykker vi lanceringen til september") == "\u{201C}Så rykker vi lanceringen til september\u{201D}", "quote")
        check(AskRules.quote("  one\n two\t three  ") == "\u{201C}one two three\u{201D}", "whitespace collapsed")
        check(AskRules.quote("  \n ") == "", "empty line")

        // Disclosure: cloud is a pink warning before and after; on-device is dim and only once answered.
        let cloud = AskRules.disclosure(provider: "claude", device: "phone", answered: false)
        check(cloud == AskDisclosure(text: "Claude answers this. Your question and the lines it reads leave this phone.", leavesDevice: true), "cloud line")
        check(AskRules.disclosure(provider: "claude", device: "iPad", answered: true)?.leavesDevice == true, "cloud stays pink")
        check(AskRules.disclosure(provider: "custom-openai", device: "phone", answered: false)?.text.hasPrefix("your OpenAI-compatible server answers") == true, "custom name")
        for local in ["builtin-ai", "ollama"] {
            check(AskRules.disclosure(provider: local, device: "phone", answered: false) == nil, "\(local): nothing before an answer")
            let line = AskRules.disclosure(provider: local, device: "iPad", answered: true)
            check(line == AskDisclosure(text: "Answered on this iPad. Nothing was sent.", leavesDevice: false), "\(local): on-device line")
        }
        check(AskRules.disclosure(provider: nil, device: "phone", answered: true) == nil, "no provider")
        check(AskRules.disclosure(provider: "mystery", device: "phone", answered: true) == nil, "unknown provider says nothing")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
