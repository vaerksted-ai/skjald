import Foundation

// Checks the memory, heat and Low Power rules (Sources/Features/Session/RuntimeSafeguards.swift and the notice in
// RecordingRules.swift). Run with scripts/test-runtime-safeguards.sh.

var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String, line: Int = #line) {
    if actual != expected {
        failures += 1
        print("FAIL line \(line): \(what): got \(actual), expected \(expected)")
    }
}

// Memory pre-flight
let need = RuntimeSafeguards.writeUpNeedMB(modelBytes: 1_019 * 1_048_576, contextTokens: 4096)
expect(need, 1019 + 4096 * 150_000 / 1_048_576 + 300, "need = weights + KV + headroom")
expect(RuntimeSafeguards.writeUpMemory(availableMB: need, needMB: need), .enough, "exactly enough")
expect(RuntimeSafeguards.writeUpMemory(availableMB: nil, needMB: need), .enough, "unknown memory refuses nothing")
if case .notEnough(let message) = RuntimeSafeguards.writeUpMemory(availableMB: 500, needMB: need) {
    expect(FailureText.kind(message), .memory, "the message is read as a memory failure")
    expect(message.contains("500 MB"), true, "it says what is free")
} else {
    failures += 1; print("FAIL: 500 MB must be refused")
}

// Memory warning
expect(RuntimeSafeguards.shouldReleaseSpeechModelOnWarning(writingUp: false), true, "a warning frees the speech model")
expect(RuntimeSafeguards.shouldReleaseSpeechModelOnWarning(writingUp: true), false, "a write-up freed it already")

// Heat and Low Power
expect(DeviceLoad(thermal: 1, lowPower: false).reduced, false, "fair is normal work")
expect(DeviceLoad(thermal: 2, lowPower: false).reduced, true, "serious reduces")
expect(DeviceLoad(thermal: 0, lowPower: true).reduced, true, "Low Power reduces")
expect(RuntimeSafeguards.llamaThreads(cores: 6, load: .normal), 5, "usual threads")
expect(RuntimeSafeguards.llamaThreads(cores: 6, load: DeviceLoad(thermal: 2, lowPower: false)), 2, "halved when hot")
expect(RuntimeSafeguards.llamaThreads(cores: 1, load: DeviceLoad(thermal: 3, lowPower: true)), 1, "never zero")
expect(RuntimeSafeguards.deferWriteUp(DeviceLoad(thermal: 2, lowPower: false)), false, "serious still writes")
expect(RuntimeSafeguards.deferWriteUp(DeviceLoad(thermal: 3, lowPower: false)), true, "critical waits")
expect(RuntimeSafeguards.deferWriteUp(DeviceLoad(thermal: 0, lowPower: true)), false, "Low Power writes")

// The notice
let hot = RecordingNotices.deviceLoadNotice(DeviceLoad(thermal: 2, lowPower: false), device: "phone")
expect(hot.tag, "Running hot", "hot tag")
expect(hot.body.contains("phone"), true, "names the device")
let low = RecordingNotices.deviceLoadNotice(DeviceLoad(thermal: 0, lowPower: true), device: "iPad")
expect(low.tag, "Low Power Mode", "low power tag")
func current(_ load: DeviceLoad, dismissed: Set<RecordingNoticeKind> = [], audio: AudioProblem? = nil) -> RecordingNotice? {
    RecordingNotices.current(recording: true, seconds: 60, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil,
                             dismissed: dismissed, audioProblem: audio, deviceLoad: load)
}
expect(current(.normal) == nil, true, "nothing when cool")
expect(current(DeviceLoad(thermal: 3, lowPower: false))?.kind, .deviceLoad, "shows when critical")
expect(current(DeviceLoad(thermal: 3, lowPower: false), dismissed: [.deviceLoad]) == nil, true, "stays away once answered")
expect(current(DeviceLoad(thermal: 3, lowPower: false), audio: .diskFull)?.kind, .audio, "a lost recording outranks heat")

if failures > 0 { print("\(failures) failure(s)"); exit(1) }
print("runtime safeguards: ok")
