import Foundation

// Exercises the intelligence surface from Swift against the real Rust core:
//   ask()                  through a provider over HTTP, and through the built-in model, which is a
//                          Swift object (LlmGenerator) that Rust calls back into
//   write_outcome()        and the outcome-written event arriving in a Swift EventListener
//   transcribe_rest()      refusing plainly when no engine is registered
// Driven by scripts/test-swift-intelligence.sh; not part of any app.

final class Recorder: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var events: [(String, String)] = []
    func onEvent(name: String, payloadJson: String) {
        lock.lock(); events.append((name, payloadJson)); lock.unlock()
    }
    private func find(_ name: String) -> String? {
        lock.lock(); defer { lock.unlock() }
        return events.first { $0.0 == name }?.1
    }
    func wait(for name: String, seconds: Double = 20) async -> String? {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            if let hit = find(name) { return hit }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        return nil
    }
}

/// Stands in for SkjaldLlamaGenerator: answers in the sidecar's response format.
final class FakeGenerator: LlmGenerator, @unchecked Sendable {
    private let lock = NSLock()
    private(set) var requests: [String] = []
    func generate(requestJson: String, requestId: String) throws -> String {
        lock.lock(); requests.append(requestJson); lock.unlock()
        let reply = #"{\"found\": true, \"answer\": \"The 13th.\", \"cited_line_ids\": [\"L2\"]}"#
        return "{\"type\":\"response\",\"text\":\"\(reply)\",\"error\":null}"
    }
    func cancel(requestId: String) {}
}

func check(_ ok: Bool, _ message: String) {
    if ok { print("ok: \(message)") } else { print("FAIL: \(message)"); exit(1) }
}

let path = CommandLine.arguments[1]
let mode = CommandLine.arguments[2]   // "http" or "builtin"
do {
    let core = try await openCore(dbPath: path)
    let recorder = Recorder()
    core.setEventListener(listener: recorder)

    if mode == "http" {
    // 1. A cloud-style provider over HTTP (the script runs a local OpenAI-compatible server).
    check(try await core.outcomeModelProvider() == "custom-openai", "provider is reported")
    let answer = try await core.ask(meetingId: "m1", question: "When is the launch?", language: nil)
    check(answer.found && answer.answer == "The 13th.", "ask answers through the provider")
    check(answer.citations.count == 1 && answer.citations[0].text == "We move the launch to the 13th.",
          "the citation is the stored, corrected line")
    check(answer.citations[0].t == 74, "the citation carries its time")

    // 2. write_outcome: returns at once, finishes with an event.
    try await core.writeOutcome(meetingId: "m1", language: "en")
    let written = await recorder.wait(for: "outcome-written")
    check(written != nil && written!.contains("\"meetingId\":\"m1\""), "outcome-written arrives in Swift")

    // 3. An empty session fails with the plain sentence.
    do {
        try await core.writeOutcome(meetingId: "empty", language: nil)
        check(false, "writing an empty session should fail")
    } catch {
        check("\(error)".contains("There is no transcript to write an outcome from yet"), "empty session -> plain error")
    }

    // 5. No transcribe-the-rest engine registered.
    do {
        try await core.transcribeRest(meetingId: "m1")
        check(false, "transcribe_rest should refuse")
    } catch {
        check("\(error)".contains("available in this build"), "transcribe_rest refuses plainly: \(error)")
    }
    check(await recorder.wait(for: "retranscription-error", seconds: 2) != nil, "and says so with an event")
    }

    if mode == "builtin" {
    // 4. The built-in model: Rust calls the Swift generator.
    let generator = FakeGenerator()
    core.setLlmGenerator(generator: generator)
    let local = try await core.ask(meetingId: "m1", question: "When is the launch?", language: nil)
    check(local.found && local.answer == "The 13th.", "ask answers through the Swift generator")
    check(generator.requests.count == 1 && generator.requests[0].contains("\"type\":\"generate\""),
          "the generator received the sidecar-format request")
    check(generator.requests[0].contains("When is the launch?"), "the request carries the question")

    }
    print("DONE")
} catch {
    print("failed: \(error)")
    exit(1)
}
