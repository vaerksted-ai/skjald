import Foundation

// Exercises the hviske (Danish) engine through the UniFFI surface the app uses. Without weights (the
// default, and what CI can run) it checks what a device that does not have them sees: the capability,
// the status, a plain refusal, and that a failed choice saves nothing. With a model folder and an audio
// file it also imports through hviske. Driven by scripts/test-swift-hviske.sh. Not part of any app.
//
//   hviske <db path> [<hviske model folder> <audio file>]

var failures = 0
func check(_ condition: Bool, _ message: String) {
    print(condition ? "ok   \(message)" : "FAIL \(message)")
    if !condition { failures += 1 }
}

let dbPath = CommandLine.arguments[1]
let realModel = CommandLine.arguments.count > 3 ? CommandLine.arguments[2] : nil
let audio = CommandLine.arguments.count > 3 ? CommandLine.arguments[3] : nil
let name = "hviske-v5-tiny"
let required = ["encoder.onnx", "encoder.onnx.data", "decoder.int8.onnx", "mel_filters.npy",
                "tokenizer.json", "config.json", "generation_config.json"]

func refused(_ what: String, _ body: () async throws -> Void) async -> String? {
    do { try await body(); print("FAIL \(what): did not throw"); failures += 1; return nil }
    catch { return "\(error)" }
}

do {
    let core = try await openCore(dbPath: dbPath)
    check(core.enginesCapabilities().hviske, "this build carries hviske")
    check(core.enginesStatus().hviskeLoaded == nil, "nothing loaded yet")
    check(await core.enginesSavedChoice() == nil, "no choice saved yet")

    // A device without the weights.
    var status = core.enginesHviskeStatus()
    check(status.model == "hviske-v5-tiny", "the model has its name")
    check(!status.installed, "the model is not installed")
    check(Set(status.missing) == Set(required), "every required file is named as missing (\(status.missing.count))")

    if let message = await refused("unknown engine", { try await core.enginesChoose(provider: "nope", model: "x") }) {
        check(message.contains("Unknown speech engine"), "an unknown engine is refused plainly")
    }
    if let message = await refused("use without weights", { try await core.enginesUseHviske(modelName: name) }) {
        check(message.contains("not on this device"), "using hviske without the weights says so: \(message)")
    }
    _ = await refused("choose without weights", { try await core.enginesChoose(provider: "hviske", model: name) })
    check(try await core.enginesApplySavedChoice() == nil, "a failed choice saves nothing")
    check(await core.enginesSavedChoice() == nil, "the saved choice is still empty")
    check(core.enginesStatus().hviskeLoaded == nil, "and loads nothing")
    // Switching hviske off with nothing to go back to means Parakeet's default, whose model is not here either.
    if let message = await refused("leave without a model", { try await core.enginesLeaveHviske() }) {
        check(message.contains("not downloaded"), "leaving says the fallback model is not on the device: \(message)")
    }
    check(await core.enginesSavedChoice() == nil, "and still saves nothing")

    // Files that are there but are not a model: installed by name, refused at load, still nothing saved.
    let models = URL(fileURLWithPath: core.modelsDirectory()).appendingPathComponent("hviske").appendingPathComponent(name)
    try FileManager.default.createDirectory(at: models, withIntermediateDirectories: true)
    for file in required { try Data("x".utf8).write(to: models.appendingPathComponent(file)) }
    status = core.enginesHviskeStatus()
    check(status.installed && status.missing.isEmpty, "a complete folder reads as installed")
    if let message = await refused("load garbage", { try await core.enginesChoose(provider: "hviske", model: name) }) {
        check(message.contains("Failed to load hviske model"), "a folder that is not a model is refused at load: \(message)")
    }
    check(try await core.enginesApplySavedChoice() == nil, "a refused load still saves nothing")
    check(core.enginesStatus().hviskeLoaded == nil, "and leaves nothing loaded")
    try FileManager.default.removeItem(at: models)

    // The real thing, when given weights and a recording.
    if let realModel, let audio {
        try FileManager.default.createSymbolicLink(at: models, withDestinationURL: URL(fileURLWithPath: realModel))
        check(core.enginesHviskeStatus().installed, "the real model is installed")
        let started = Date()
        try await core.enginesChoose(provider: "hviske", model: name)
        print("     load + register + save: \(String(format: "%.1f", Date().timeIntervalSince(started))) s")
        check(core.enginesStatus().hviskeLoaded == name, "hviske is loaded and registered")
        check(try await core.enginesApplySavedChoice() == "hviske", "the choice is saved")

        let begun = Date()
        let done = try await core.importStart(request: ImportStart(
            sourcePath: audio, title: "Dansk", language: nil, model: nil, provider: nil, tag: nil, date: nil))
        print("     import: \(String(format: "%.1f", Date().timeIntervalSince(begun))) s, \(done.segmentsCount) lines")
        check(done.segmentsCount > 0, "the import produced lines")
        let view = try await core.session(meetingId: done.meetingId)
        for line in view.lines.prefix(5) { print("     > \(line.text)") }
        check(view.lines.allSatisfy { !$0.text.isEmpty }, "every line carries text")
    } else {
        print("     (no weights given: the import part is skipped)")
    }
} catch {
    print("FAIL unexpected error: \(error)")
    failures += 1
}

print(failures == 0 ? "OK" : "FAILED (\(failures))")
exit(failures == 0 ? 0 : 1)
