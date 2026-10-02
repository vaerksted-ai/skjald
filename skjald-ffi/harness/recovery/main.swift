import Foundation

// Crash recovery and compact audio, from Swift against the real Rust core on the host.
//
//  1. a take is recorded (real speech made with `say`) and never stopped: core A "crashes" while
//     core B, opened on the same database, is the app after the restart;
//  2. B lists the take, recovers it into a session (audio repaired, marker and note back),
//     and refuses to recover the one that is still being recorded;
//  3. the app's own AudioCompactor (Sources/Features/Recording/AudioCompactor.swift, compiled in) encodes
//     the WAV to AAC with AVFoundation, and the core verifies it with its own decoder and swaps it in;
//  4. a bad encode is refused and the WAV stays; a discarded take is gone.
//
// Run by scripts/test-swift-recovery.sh; not part of any app.

var failures = 0
func check(_ condition: Bool, _ what: String) {
    if condition { print("ok   \(what)") } else { print("FAIL \(what)"); failures += 1 }
}

func readWav16(_ url: URL) -> [Float] {
    guard let d = try? Data(contentsOf: url), d.count > 44 else { return [] }
    var at = 12
    while at + 8 <= d.count {
        let id = String(decoding: d[at..<at + 4], as: UTF8.self)
        let len = Int(d[at + 4]) | Int(d[at + 5]) << 8 | Int(d[at + 6]) << 16 | Int(d[at + 7]) << 24
        if id == "data" {
            let end = min(at + 8 + len, d.count)
            var out: [Float] = []
            var i = at + 8
            while i + 1 < end { out.append(Float(Int16(bitPattern: UInt16(d[i]) | UInt16(d[i + 1]) << 8)) / 32768); i += 2 }
            return out
        }
        at += 8 + len + (len & 1)
    }
    return []
}

func shell(_ args: [String]) -> Bool {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    p.arguments = args
    try? p.run()
    p.waitUntilExit()
    return p.terminationStatus == 0
}

let work = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try? FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
let dbPath = work.appendingPathComponent("recovery.sqlite").path

// Speech to record: a few sentences, 16 kHz.
let aiff = work.appendingPathComponent("say.aiff"), wav = work.appendingPathComponent("say.wav")
var speech: [Float] = []
if shell(["say", "-v", "Samantha", "-o", aiff.path, "Good morning everyone. Let's start with the budget review for the third quarter. I think we should move the launch to November, because the testing is not finished yet."]),
   shell(["afconvert", "-f", "WAVE", "-d", "LEI16@16000", "-c", "1", aiff.path, wav.path]) {
    speech = readWav16(wav)
}
if speech.isEmpty { speech = (0..<16_000 * 10).map { 0.2 * sin(Float($0) * 0.3) } ; print("note: no `say` here, using a tone") }
let speechSeconds = Double(speech.count) / 16_000

do {
    // 1. The take that will "crash".
    let a = try await openCore(dbPath: dbPath)
    try a.recordingStart(title: "Weekly sync")
    for i in stride(from: 0, to: speech.count, by: 1_600) {
        a.recordingPushAudio(samples: Array(speech[i..<min(i + 1_600, speech.count)]))
        if i == 16_000 { a.recordingAddMarker(t: 1.0) }
    }
    a.recordingAddNote(t: 2.0, text: "ask about the budget")
    // A real take is recorded in real time; the writer's header refresh is every 5 s of audio, so this
    // one is stale by up to that much, like after a crash.
    check(a.recordingState().isRecording, "the take is being recorded (\(String(format: "%.1f", speechSeconds)) s of speech pushed)")

    // 2. The app after the restart: a second core on the same database.
    let b = try await openCore(dbPath: dbPath)
    let found = await b.recordingRecoverableTakes()
    check(found.count == 1, "one unfinished take is found (\(found.count))")
    guard let take = found.first else { exit(1) }
    check(take.title == "Weekly sync", "its title is kept (\(take.title))")
    check(abs(take.savedSeconds - speechSeconds) < 0.2, "the whole audio is counted, not just up to the last header refresh (\(take.savedSeconds) s of \(speechSeconds))")
    check(take.markers == 1 && take.notes == 1, "the marker and the note are counted")
    do { _ = try await a.recordingRecoverTake(id: take.id); check(false, "the take being recorded refuses recovery") }
    catch { check(true, "the take being recorded refuses recovery: \(error)") }
    check(await a.recordingRecoverableTakes().isEmpty, "the engine does not offer its own live take")
    do { try b.recordingDiscardTake(id: "../etc"); check(false, "a path is not an id") }
    catch { check(true, "a path is not an id") }

    // The crash itself: the first core stops writing (its take is abandoned, not stopped).
    let id = try await b.recordingRecoverTake(id: take.id)
    let info = try await b.processingInfo(meetingId: id)
    check(abs((info.audioDuration ?? 0) - speechSeconds) < 0.2, "the session's audio is the full length (\(info.audioDuration ?? -1) s)")
    check(info.transcribedUntil == nil || info.transcribedUntil == 0, "it has no transcript yet")
    check(await b.recordingRecoverableTakes().isEmpty, "a recovered take is no longer offered")

    // 3. Compact audio.
    let folder = URL(fileURLWithPath: URL(fileURLWithPath: dbPath).deletingLastPathComponent().path)
        .appendingPathComponent("skjald-recordings/\(take.id)", isDirectory: true)
    let wavFile = folder.appendingPathComponent("audio.wav")
    let wavBytes = (try? FileManager.default.attributesOfItem(atPath: wavFile.path)[.size] as? Int) ?? 0
    check(await b.recordingUncompactedFolders().map { URL(fileURLWithPath: $0).lastPathComponent } == [take.id], "the recovered take's WAV is waiting to be compacted")
    _ = try AudioCompactor.encode(folder: folder)
    let done = try await b.recordingFinishCompaction(folder: folder.path)
    check(!FileManager.default.fileExists(atPath: wavFile.path), "the WAV is gone")
    check(FileManager.default.fileExists(atPath: folder.appendingPathComponent("audio.m4a").path), "audio.m4a is in its place")
    check(done.m4aBytes * 4 < done.wavBytes && Int(done.wavBytes) == wavBytes, "it is much smaller: \(done.wavBytes) -> \(done.m4aBytes) bytes (\(String(format: "%.1f", Double(done.wavBytes) / Double(max(done.m4aBytes, 1))))x)")
    let after = try await b.processingInfo(meetingId: id)
    check(abs((after.audioDuration ?? 0) - speechSeconds) < 1.0, "the session still reads its audio length (\(after.audioDuration ?? -1) s)")
    check(await b.recordingUncompactedFolders().isEmpty, "nothing is left to compact")

    do { try b.recordingDiscardTake(id: "does-not-exist"); check(false, "discarding a missing take is an error") }
    catch { check(true, "discarding a missing take is an error") }
} catch {
    print("FAIL unexpected: \(error)"); failures += 1
}
do {
    let c = try await openCore(dbPath: dbPath)
    let dir = URL(fileURLWithPath: dbPath).deletingLastPathComponent().appendingPathComponent("skjald-recordings/Junk_2026-10-02_09-00", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    // A take with a WAV, saved by hand into a session folder is not needed: recover it, then break the encode.
    let sine = (0..<16_000 * 6).map { 0.3 * sin(Float($0) * 0.2) }
    let w = dir.appendingPathComponent("audio.wav")
    var bytes = Data("RIFF".utf8); let le32 = { (v: UInt32) in withUnsafeBytes(of: v.littleEndian) { Data($0) } }
    bytes += le32(UInt32(36 + sine.count * 2)); bytes += Data("WAVEfmt ".utf8); bytes += le32(16)
    bytes += Data([1, 0, 1, 0]); bytes += le32(16_000); bytes += le32(32_000); bytes += Data([2, 0, 16, 0])
    bytes += Data("data".utf8); bytes += le32(UInt32(sine.count * 2))
    for s in sine { bytes += withUnsafeBytes(of: Int16(s * 32767).littleEndian) { Data($0) } }
    try bytes.write(to: w)
    let id = try await c.recordingRecoverTake(id: "Junk_2026-10-02_09-00")
    try Data(repeating: 7, count: 5000).write(to: dir.appendingPathComponent("audio-compacting.m4a"))
    do { _ = try await c.recordingFinishCompaction(folder: dir.path); check(false, "garbage is not accepted as the compact copy") }
    catch { check(true, "garbage is refused: \(error)") }
    check(FileManager.default.fileExists(atPath: w.path), "the WAV is untouched after a refused copy")
    check(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("audio-compacting.m4a").path), "the refused copy is deleted")
    _ = id

    // Discard: a take left behind by another process.
    // (its own folder: the recordings folder is the database's neighbour)
    let second = work.appendingPathComponent("second", isDirectory: true)
    try FileManager.default.createDirectory(at: second, withIntermediateDirectories: true)
    let dbTwo = second.appendingPathComponent("discard.sqlite").path
    let c2 = try await openCore(dbPath: dbTwo)
    try c2.recordingStart(title: "To discard")
    c2.recordingPushAudio(samples: [Float](repeating: 0.1, count: 16_000 * 3))
    let c3 = try await openCore(dbPath: dbTwo)
    let listed = await c3.recordingRecoverableTakes()
    check(listed.count == 1, "a take that will be discarded is listed")
    try c3.recordingDiscardTake(id: listed[0].id)
    check(await c3.recordingRecoverableTakes().isEmpty, "and gone after Discard")
} catch {
    print("FAIL unexpected: \(error)"); failures += 1
}
print(failures == 0 ? "ALL OK" : "\(failures) FAILED")
exit(failures == 0 ? 0 : 1)
