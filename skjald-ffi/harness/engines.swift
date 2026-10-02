import Foundation

// Exercises the ONNX engines through the UniFFI surface the app uses: Parakeet registered as the
// importer's engine, an audio import, the diarization that follows it (events and the speakers the
// Session screen reads), naming a voice (which enrols it) and a second import that recognises the
// name. Real models, real audio; driven by scripts/test-swift-engines.sh. Not part of any app.

var failures = 0
func check(_ condition: Bool, _ message: String) {
    print(condition ? "ok   \(message)" : "FAIL \(message)")
    if !condition { failures += 1 }
}

final class Probe: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var seen: [String] = []
    func onEvent(name: String, payloadJson: String) {
        lock.lock(); seen.append(name); lock.unlock()
        if name.hasPrefix("diarization-") && name != "diarization-progress" { print("     event \(name) \(payloadJson)") }
    }
    func count(_ name: String) -> Int { lock.lock(); defer { lock.unlock() }; return seen.filter { $0 == name }.count }
}

func waitFor(_ what: String, seconds: Double, _ condition: () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        if condition() { return true }
        try? await Task.sleep(nanoseconds: 250_000_000)
    }
    print("     timed out waiting for \(what)")
    return false
}

let dbPath = CommandLine.arguments[1]
let audio = CommandLine.arguments[2]
let model = "parakeet-tdt-0.6b-v3-int8"

do {
    let core = try await openCore(dbPath: dbPath)
    let probe = Probe()
    core.setEventListener(listener: probe)

    let caps = core.enginesCapabilities()
    check(caps.parakeet && caps.diarization, "this build carries Parakeet and diarization")
    check(core.enginesStatus().parakeetLoaded == nil, "nothing loaded yet")

    // Parakeet.
    var t = Date()
    try await core.enginesUseParakeet(modelName: model)
    print("     load + register: \(String(format: "%.1f", Date().timeIntervalSince(t))) s")
    check(core.enginesStatus().parakeetLoaded == model, "Parakeet is loaded and registered")

    // Import: the importer's engine is Parakeet; diarization starts by itself afterwards.
    t = Date()
    let first = try await core.importStart(request: ImportStart(
        sourcePath: audio, title: "First", language: nil, model: nil, provider: "parakeet", tag: nil, date: nil))
    print("     import: \(String(format: "%.1f", Date().timeIntervalSince(t))) s, \(first.segmentsCount) lines")
    check(first.segmentsCount == 4, "four lines transcribed")
    t = Date()
    check(await waitFor("diarization-complete", seconds: 300) { probe.count("diarization-complete") >= 1 }, "who spoke finished by itself")
    print("     diarization after import: \(String(format: "%.1f", Date().timeIntervalSince(t))) s")
    var view = try await core.session(meetingId: first.meetingId)
    let names = view.lines.map { $0.speakerName ?? "-" }
    print("     speakers per line: \(names)")
    check(Set(names).count == 2 && !names.contains("-"), "two voices, every line has one")
    check(names[0] == names[2] && names[1] == names[3] && names[0] != names[1], "the voices alternate")
    check(!view.diarizationRunning, "the session says diarization is done")

    // Naming a voice enrols it (in the background).
    let ids = view.lines.compactMap { $0.speakerId }
    _ = try await core.nameVoice(speakerId: ids[0], name: "Mette")
    _ = try await core.nameVoice(speakerId: ids[1], name: "Jonas")
    print("     waiting for the voice prints to be stored...")
    try? await Task.sleep(nanoseconds: 40_000_000_000)

    let second = try await core.importStart(request: ImportStart(
        sourcePath: audio, title: "Second", language: nil, model: nil, provider: "parakeet", tag: nil, date: nil))
    check(await waitFor("second diarization-complete", seconds: 300) { probe.count("diarization-complete") >= 2 }, "second session diarized")
    view = try await core.session(meetingId: second.meetingId)
    let again = view.lines.map { $0.speakerName ?? "-" }
    print("     speakers per line, second session: \(again)")
    check(again == ["Mette", "Jonas", "Mette", "Jonas"], "the named voices are recognised in the next meeting")

    // Re-running on demand.
    let n = try await core.enginesDiarize(meetingId: first.meetingId)
    check(n == 2, "enginesDiarize finds two voices again")
} catch {
    check(false, "unexpected error: \(error)")
}

print(failures == 0 ? "OK" : "FAILED (\(failures))")
exit(failures == 0 ? 0 : 1)
