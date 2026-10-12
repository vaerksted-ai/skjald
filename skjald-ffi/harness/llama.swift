import Foundation

// Runs the real on-device generator (SkjaldLlmGenerator -> llama.framework, macOS slice, CPU)
// through the core's write_outcome on a seeded transcript, and prints tokens per second.
// Driven by scripts/test-llama-generator.sh; host (Mac) only, not part of any app.
//
//   llama <db> direct <modelPath>   generate() calls against the model, no core
//   llama <db> outcome              write_outcome through the core with the built-in provider
//   llama <db> missing              write_outcome with the model file absent: plain message

final class Recorder: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var events: [(String, String)] = []
    func onEvent(name: String, payloadJson: String) {
        lock.lock(); events.append((name, payloadJson)); lock.unlock()
    }
    func wait(for names: [String], seconds: Double) async -> (String, String)? {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            lock.lock(); let hit = events.first { names.contains($0.0) }; lock.unlock()
            if let hit { return hit }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
        return nil
    }
}

func check(_ ok: Bool, _ message: String) {
    if ok { print("ok: \(message)") } else { print("FAIL: \(message)"); exit(1) }
}

func report(_ label: String) {
    let s = SkjaldLlamaCpp.lastStats
    let prompt = s.promptSeconds > 0 ? Double(s.promptTokens) / s.promptSeconds : 0
    let gen = s.generateSeconds > 0 ? Double(s.generatedTokens) / s.generateSeconds : 0
    print(String(format: "stats %@: prompt %d tokens in %.1fs (%.1f tok/s), generated %d tokens in %.1fs (%.2f tok/s)",
                 label, s.promptTokens, s.promptSeconds, prompt, s.generatedTokens, s.generateSeconds, gen))
}

let path = CommandLine.arguments[1]
let mode = CommandLine.arguments[2]
do {
    if mode == "direct" {
        let model = CommandLine.arguments[3]
        let generator = SkjaldLlmGenerator()
        let request: [String: Any] = [
            "type": "generate",
            "prompt": "<|im_start|>user\nName three primary colours, one per line.<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n",
            "max_tokens": 48, "context_size": 4096, "model_path": model,
            "temperature": 0.0, "stop_tokens": ["<|im_end|>"],
        ]
        let json = String(decoding: try JSONSerialization.data(withJSONObject: request), as: UTF8.self)
        let reply = try generator.generate(requestJson: json, requestId: "direct-1")
        print(reply)
        report("direct")
        check(reply.contains("\"error\":null") && reply.lowercased().contains("red"), "the model answered")

        // A cancel that arrives before its request starts applies; it never stops another request.
        generator.cancel(requestId: "early")
        var short = request
        short["max_tokens"] = 8
        let shortJson = String(decoding: try JSONSerialization.data(withJSONObject: short), as: UTF8.self)
        let cancelled = try generator.generate(requestJson: shortJson, requestId: "early")
        check(cancelled.contains("cancelled"), "a cancel that arrives first stops that request")
        let other = try generator.generate(requestJson: shortJson, requestId: "other")
        check(other.contains("\"error\":null"), "and does not stop another request")
        print("DONE")
        exit(0)
    }

    let core = try await openCore(dbPath: path)
    let recorder = Recorder()
    core.setEventListener(listener: recorder)
    core.setLlmGenerator(generator: SkjaldLlmGenerator())
    if mode == "init" {
        print("DONE")
        exit(0)
    }
    check(try await core.outcomeModelProvider() == "builtin-ai", "the saved provider is the built-in model")
    if mode == "missing" {
        do {
            try await core.writeOutcome(meetingId: "m1", language: "en")
            // The write runs in the background: the failure arrives as an event.
            let failed = await recorder.wait(for: ["outcome-failed", "outcome-written"], seconds: 30)
            check(failed?.0 == "outcome-failed", "the write fails")
            print("message: \(failed?.1 ?? "")")
            check((failed?.1 ?? "").contains("Settings"), "the message points to Settings")
        } catch {
            print("message: \(error)")
            check("\(error)".contains("Settings"), "the message points to Settings")
        }
        print("DONE")
        exit(0)
    }
    let started = Date()
    try await core.writeOutcome(meetingId: "m1", language: "en")
    let done = await recorder.wait(for: ["outcome-written", "outcome-failed"], seconds: 3000)
    print(String(format: "outcome took %.0fs", Date().timeIntervalSince(started)))
    check(done?.0 == "outcome-written", "outcome-written arrives (\(done?.0 ?? "timeout") \(done?.1 ?? ""))")
    report("outcome")
    let session = try await core.session(meetingId: "m1")
    print("session:")
    print(String(describing: session).prefix(2500))
    print("DONE")
} catch {
    print("failed: \(error)")
    exit(1)
}
