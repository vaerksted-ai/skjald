import Darwin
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

/// The footprint the system counts against the process, in MB.
func footprintMB() -> Int {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
    let status = withUnsafeMutablePointer(to: &info) { pointer in
        pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
            task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
        }
    }
    return status == KERN_SUCCESS ? Int(info.phys_footprint / 1_048_576) : -1
}

final class Probe: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var seen: [String] = []
    func onEvent(name: String, payloadJson: String) { lock.lock(); seen.append(name); lock.unlock() }
    func count(_ name: String) -> Int { lock.lock(); defer { lock.unlock() }; return seen.filter { $0 == name }.count }
}

/// Who-spoke analysis starts by itself after an import: let it finish so it does not blur the memory readings.
func settle(_ probe: Probe, after expected: Int) async {
    let end = Date().addingTimeInterval(180)
    while Date() < end, probe.count("diarization-complete") + probe.count("diarization-error") < expected {
        try? await Task.sleep(nanoseconds: 250_000_000)
    }
    try? await Task.sleep(nanoseconds: 1_500_000_000)
}

func refused(_ what: String, _ body: () async throws -> Void) async -> String? {
    do { try await body(); print("FAIL \(what): did not throw"); failures += 1; return nil }
    catch { return "\(error)" }
}

do {
    let core = try await openCore(dbPath: dbPath)
    check(core.enginesCapabilities().hviske, "this build carries hviske")
    check(core.enginesStatus().hviskeLoaded == nil, "nothing loaded yet")
    let firstChoice = await core.enginesSavedChoice()
    check(firstChoice == nil, "no choice saved yet")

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
    // "Use hviske for Danish" is on until switched off, and switching it off needs no other model any more: it is a switch
    // on top of the chosen engine, not the engine.
    let onByDefault = await core.enginesHviskeForDanish()
    check(onByDefault, "Use hviske for Danish is on by default")
    try await core.enginesLeaveHviske()
    let afterOff = await core.enginesHviskeForDanish()
    check(!afterOff, "switching it off works with nothing else installed")
    check(await core.enginesSavedChoice() == nil, "and still saves nothing")
    if let message = await refused("switch on without weights", { try await core.enginesSetHviskeForDanish(on: true) }) {
        check(message.contains("not on this device"), "switching it on without the weights says so: \(message)")
    }
    let stillOff = await core.enginesHviskeForDanish()
    check(!stillOff, "and the switch stays off")
    // No engine at all: the preview names Whisper and says nothing about hviske (nothing was ever installed).
    let none = core.enginesRoutePreview(language: "da")
    check(none.label == "DA \u{00B7} Whisper", "with only Whisper's slot, Danish is read by Whisper: \(none.label)")

    // Files that are there but are not a model: installed by name, refused at load, still nothing saved.
    let models = URL(fileURLWithPath: core.modelsDirectory()).appendingPathComponent("hviske").appendingPathComponent(name)
    try FileManager.default.createDirectory(at: models, withIntermediateDirectories: true)
    for file in required { try Data("x".utf8).write(to: models.appendingPathComponent(file)) }
    status = core.enginesHviskeStatus()
    check(status.installed && status.missing.isEmpty, "a complete folder reads as installed")
    if let message = await refused("load garbage", { try await core.enginesUseHviske(modelName: name) }) {
        check(message.contains("Failed to load hviske model"), "a folder that is not a model is refused at load: \(message)")
    }
    check(try await core.enginesApplySavedChoice() == nil, "a refused load still saves nothing")
    check(core.enginesStatus().hviskeLoaded == nil, "and leaves nothing loaded")
    try FileManager.default.removeItem(at: models)

    // The real thing, when given weights and a recording.
    if let realModel, let audio {
        let probe = Probe()
        core.setEventListener(listener: probe)
        try FileManager.default.createSymbolicLink(at: models, withDestinationURL: URL(fileURLWithPath: realModel))
        check(core.enginesHviskeStatus().installed, "the real model is installed")
        let before = footprintMB()
        let started = Date()
        try await core.enginesUseHviske(modelName: name)
        try await core.enginesSetHviskeForDanish(on: true)
        let loaded = footprintMB()
        print("     load + register + save: \(String(format: "%.1f", Date().timeIntervalSince(started))) s; footprint \(before) -> \(loaded) MB")
        check(core.enginesStatus().hviskeLoaded == name, "hviske is loaded and registered")
        let switchOn = await core.enginesHviskeForDanish()
        check(core.enginesHviskeStatus().installed && switchOn, "the switch is on")
        let danish = core.enginesRoutePreview(language: "da")
        check(danish.engine == "hviske" && danish.label == "DA \u{00B7} hviske", "a Danish meeting is read by hviske: \(danish.label)")
        let english = core.enginesRoutePreview(language: "en")
        // This harness registers hviske and no Whisper, so hviske is all there is: it keeps reading, and says it is only Danish.
        check(english.engine == "hviske" && english.note != nil, "with no Whisper installed an English meeting still gets hviske, with a note: \(english.note ?? "-")")

        // The app asks for the saved engine from several places at once (every core it opens, the start of a recording). One copy
        // of the model is ~700 MB on a phone and an iPhone is killed at 2 GB, so concurrent callers must share one load. Counted
        // through the diagnostics log ("hviske ... loaded in"), because a Mac's footprint for a reload is not the phone's.
        func loads() -> Int {
            let log = diagExport().flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
            return log.components(separatedBy: "hviske \(name) loaded in").count - 1
        }
        _ = core.speechEngineRelease()
        try? await Task.sleep(nanoseconds: 1_000_000_000)
        let loadsBefore = loads()
        _ = try await core.enginesApplySavedChoiceLazy()
        check(core.enginesStatus().hviskeLoaded == name, "registering lazily registers the engine")
        check(loads() == loadsBefore, "and does not load the model")
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<4 { group.addTask { _ = await core.enginesPrepareTake(language: "da") } }
        }
        check(loads() - loadsBefore == 1, "four concurrent callers load the model once, not four times (\(loads() - loadsBefore) loads)")
        let loadsNow = loads()
        _ = await core.enginesPrepareTake(language: "da")
        check(loads() == loadsNow, "a caller that finds it loaded does not load it again")
        // A phone of 4 GB: reading Danish, the idle engine is not kept.
        core.enginesSetDeviceRamMib(mib: 3800)

        // An import with no language of its own reads in the language set in Settings: Danish, so hviske.
        try core.setSpokenLanguage(language: "da")
        let begun = Date()
        let done = try await core.importStart(request: ImportStart(
            sourcePath: audio, title: "Dansk", language: nil, model: nil, provider: nil, tag: nil, date: nil))
        print("     import: \(String(format: "%.1f", Date().timeIntervalSince(begun))) s, \(done.segmentsCount) lines")
        check(done.segmentsCount > 0, "the import produced lines")
        let view = try await core.session(meetingId: done.meetingId)
        for line in view.lines.prefix(6) { print("     > \(line.text)") }
        check(view.lines.allSatisfy { !$0.text.isEmpty }, "every line carries text")
        let facts = SettingsHostFacts(device: "Mac", deviceKind: "Mac", passcodeSet: nil, dataProtectionVerified: nil)
        let record = try await core.processingRecordForSession(meetingId: done.meetingId, facts: facts)
        check(record.transcription.engines == ["hviske"] && record.transcription.language == "da",
              "the meeting's record names hviske and Danish: \(record.transcription.engines) \(record.transcription.language ?? "-")")
        await settle(probe, after: 1)

        // Freed the way a write-up frees it, then used again.
        let used = footprintMB()
        let freed = core.speechEngineRelease()
        try? await Task.sleep(nanoseconds: 1_500_000_000)
        let after = footprintMB()
        print("     footprint: \(used) MB in use, \(after) MB after freeing")
        check(freed, "speech_engine_release says it freed something")
        check(core.enginesStatus().hviskeLoaded == name, "the engine is still registered")
        check(after < used && used - after >= 100, "the process gave memory back (\(used - after) MB)")

        let again = try await core.importStart(request: ImportStart(
            sourcePath: audio, title: "Dansk igen", language: nil, model: nil, provider: nil, tag: nil, date: nil))
        check(again.segmentsCount > 0, "after freeing it reloads by itself and transcribes again (\(again.segmentsCount) lines)")

    } else {
        print("     (no weights given: the import part is skipped)")
    }
} catch {
    print("FAIL unexpected error: \(error)")
    failures += 1
}

print(failures == 0 ? "OK" : "FAILED (\(failures))")
exit(failures == 0 ? 0 : 1)
