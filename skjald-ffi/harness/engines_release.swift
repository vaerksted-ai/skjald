import Darwin
import Foundation

// Parakeet gives its memory back: choose it, transcribe a file, free it the way a write-up does (speech_engine_release),
// check the process's memory footprint fell and that the engine is still registered, then transcribe again (it reloads
// by itself). Real model, real audio (a spoken clip made with `say`); driven by scripts/test-swift-release.sh.
//
//   engines_release <db path> <audio file>

var failures = 0
func check(_ condition: Bool, _ message: String) {
    print(condition ? "ok   \(message)" : "FAIL \(message)")
    if !condition { failures += 1 }
}

/// The footprint iOS and macOS count against the process, in MB.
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

func settle(_ probe: Probe, after expected: Int) async {
    // Who-spoke analysis starts by itself after an import; let it finish so it does not blur the measurements.
    let end = Date().addingTimeInterval(180)
    while Date() < end, probe.count("diarization-complete") + probe.count("diarization-error") < expected {
        try? await Task.sleep(nanoseconds: 250_000_000)
    }
    try? await Task.sleep(nanoseconds: 1_500_000_000)
}

let dbPath = CommandLine.arguments[1]
let audio = CommandLine.arguments[2]
let model = "parakeet-tdt-0.6b-v3-int8"

do {
    let core = try await openCore(dbPath: dbPath)
    let probe = Probe()
    core.setEventListener(listener: probe)

    let start = footprintMB()
    try await core.enginesChoose(provider: "parakeet", model: model)
    let loaded = footprintMB()
    check(core.enginesStatus().parakeetLoaded == model, "Parakeet is loaded and registered")
    print("     footprint: \(start) MB before, \(loaded) MB loaded")

    let first = try await core.importStart(request: ImportStart(
        sourcePath: audio, title: "One", language: nil, model: nil, provider: "parakeet", tag: nil, date: nil))
    check(first.segmentsCount > 0, "the first import produced lines (\(first.segmentsCount))")
    await settle(probe, after: 1)

    let used = footprintMB()
    let freed = core.speechEngineRelease()
    // Give the allocator a moment to hand pages back.
    try? await Task.sleep(nanoseconds: 1_500_000_000)
    let after = footprintMB()
    print("     footprint: \(used) MB in use, \(after) MB after freeing")
    check(freed, "speech_engine_release says it freed something")
    check(core.enginesStatus().parakeetLoaded == model, "the engine is still registered")
    check(used - after >= 200, "the process gave back at least 200 MB (\(used - after) MB)")

    let second = try await core.importStart(request: ImportStart(
        sourcePath: audio, title: "Two", language: nil, model: nil, provider: "parakeet", tag: nil, date: nil))
    check(second.segmentsCount > 0, "after freeing it reloads by itself and transcribes again (\(second.segmentsCount) lines)")

    let log = diagExport().flatMap { try? String(contentsOfFile: $0, encoding: .utf8) } ?? ""
    check(log.contains("parakeet \(model) loaded"), "the log says it loaded")
    check(log.contains("parakeet \(model) freed"), "the log says it was freed")
    print("--- log:\n\(log)---")
} catch {
    print("FAIL unexpected error: \(error)")
    failures += 1
}

print(failures == 0 ? "OK" : "FAILED (\(failures))")
exit(failures == 0 ? 0 : 1)
