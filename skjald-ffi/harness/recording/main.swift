import Foundation

// Drives the recording engine from Swift against the real Rust core on the host: consent hold,
// push audio, live transcription through a Swift TranscriptionEngine, stop, save, discard.
// Run by scripts/test-swift-recording.sh; not part of any app.

final class Recorder: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var names: [String] = []
    func onEvent(name: String, payloadJson: String) {
        lock.lock(); names.append(name); lock.unlock()
    }
    func count(_ name: String) -> Int {
        lock.lock(); defer { lock.unlock() }
        return names.filter { $0 == name }.count
    }
}

final class FakeEngine: TranscriptionEngine, @unchecked Sendable {
    private let lock = NSLock()
    private(set) var languages: [String?] = []
    func transcribe(samples: [Float], language: String?) throws -> [TranscribedLineRecord] {
        lock.lock(); languages.append(language); lock.unlock()
        return [TranscribedLineRecord(text: "hello from \(samples.count) samples", confidence: 0.9, uncertainWord: nil, uncertainStart: nil, uncertainEnd: nil, language: "en")]
    }
}

var failures = 0
func check(_ condition: Bool, _ what: String) {
    if condition { print("ok   \(what)") } else { print("FAIL \(what)"); failures += 1 }
}

func speech(_ seconds: Double) -> [Float] {
    (0..<Int(seconds * 16_000)).map { 0.2 * sin(Float($0) * 0.3) }
}
func quiet(_ seconds: Double) -> [Float] { [Float](repeating: 0, count: Int(seconds * 16_000)) }

let path = CommandLine.arguments[1]
do {
    let core = try await openCore(dbPath: path)
    let events = Recorder()
    core.setEventListener(listener: events)
    let engine = FakeEngine()
    core.recordingSetTranscriptionEngine(engine: engine)

    // Consent settings and the announcement switch.
    let settings = await core.consentSettings()
    check(settings.region.count == 2, "consent settings have a region (\(settings.region), strict=\(settings.strict))")
    let de = try await core.setConsentRegion(region: "de")
    check(de.region == "DE" && de.strict && de.language == "de", "Germany is strict and German")
    _ = try await core.setConsentRegion(region: "DK")
    check(await core.announceBeforeRecording(), "announce is on by default")
    _ = try await core.setAnnounceBeforeRecording(enabled: false)
    check(!(await core.announceBeforeRecording()), "announce can be switched off")
    do { _ = try await core.setConsentRegion(region: "Germany"); check(false, "a bad region is refused") }
    catch { check(true, "a bad region is refused") }

    // 1. A held take, released, with a marker, a note and a call gap.
    core.recordingArmHold(armed: true)
    try core.recordingStart(title: "Meeting - Oct 1, 10:00")
    check(events.count("recording-started") == 1, "recording-started was emitted")
    core.recordingPushAudio(samples: speech(2))
    core.recordingAddMarker(t: 1.0)
    var hold = core.recordingPersistenceState()
    check(hold.held && hold.state == "held" && abs(hold.bufferedSeconds - 2) < 0.01, "audio is held in memory (\(hold.bufferedSeconds) s)")
    let flushed = try core.recordingReleaseHold()
    check(abs(flushed - 2) < 0.01, "release flushed the held seconds")
    hold = core.recordingPersistenceState()
    check(!hold.held && hold.state == "released", "the hold is released")
    core.recordingSetConsentRecord(record: ConsentRecordInput(
        announcedAt: "2026-10-01T10:00:00Z", region: "DE", language: "de",
        wording: "Ich zeichne dieses Gespräch auf.", strict: true,
        participants: [ConsentParticipantRecord(name: "Mette", agreed: true)]))
    core.recordingPushAudio(samples: quiet(1.5))
    // The transcriber runs on its own thread: let the first line land before the language changes.
    for _ in 0..<200 where core.recordingState().lineCount < 1 { try await Task.sleep(nanoseconds: 20_000_000) }
    check(core.recordingState().lineCount == 1, "the first line arrived live")
    try core.recordingSetLanguage(language: "de")
    core.recordingPushAudio(samples: speech(2))
    core.recordingPushAudio(samples: quiet(1.5))
    core.recordingAddNote(t: 2.0, text: "ask about price")
    try core.recordingPause()
    var state = core.recordingState()
    check(state.isRecording && state.isPaused, "paused")
    core.recordingPushAudio(samples: speech(5))
    try core.recordingResume()
    state = core.recordingState()
    check(abs(state.activeDuration - 7.0) < 0.05, "paused audio is not counted (\(state.activeDuration) s)")
    check(state.markerCount == 1 && state.noteCount == 1, "markers and notes are counted")
    do { try core.recordingSetLanguage(language: "sv"); check(false, "an unsupported meeting language is refused") }
    catch { check(true, "an unsupported meeting language is refused") }
    check(core.recordingStorageStatus().freeBytes != nil, "free space is reported")

    let result = try await core.recordingStop()
    check(!result.discarded, "the take was kept")
    guard let id = result.meetingId else { fatalError("no meeting id") }
    check(abs(result.duration - 7.0) < 0.05, "duration is what was recorded")
    check(events.count("transcript-update") == 2, "two lines were transcribed live (\(events.count("transcript-update")))")
    check(events.count("recording-stopped") == 1, "recording-stopped was emitted")
    check(engine.languages.contains { $0 == "de" } && engine.languages.contains { $0 == nil }, "the meeting language reached the engine for the later lines only")

    let sessions = try await core.timeline()
    check(sessions.count == 1 && sessions[0].id == id && sessions[0].title == "Meeting - Oct 1, 10:00", "the session is on the timeline")
    let info = try await core.processingInfo(meetingId: id)
    check(info.markerCount == 1, "processing info counts the marker")
    check(!info.partial, "the transcript covers the audio")
    check(info.audioDuration.map { abs($0 - 7.0) < 0.1 } ?? false, "the audio file's length is readable (\(String(describing: info.audioDuration)))")

    // 2. A held take that is discarded keeps nothing.
    core.recordingArmHold(armed: true)
    try core.recordingStart(title: "Thrown away")
    core.recordingPushAudio(samples: speech(2))
    core.recordingDiscard()
    let discarded = try await core.recordingStop()
    check(discarded.discarded && discarded.meetingId == nil, "a discarded take saves nothing")
    check(try await core.timeline().count == 1, "the timeline did not grow")

    // 3. Nothing to stop.
    do { _ = try await core.recordingStop(); check(false, "stop without a recording is refused") }
    catch { check(true, "stop without a recording is refused") }
} catch {
    print("failed: \(error)")
    exit(1)
}
if failures > 0 { print("\(failures) FAILED"); exit(1) }
print("recording harness: all checks passed")
