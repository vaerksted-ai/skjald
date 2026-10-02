import Foundation

// Drives on-device speech-to-text from Swift against the real Rust core on the host: a spoken clip
// goes through the engine as a file, as a live take, as an import, as "transcribe the rest" and as
// "transcribe again", and the words must come back. Needs a Whisper model and the clips; run by
// scripts/test-swift-speech.sh, which makes the clips with `say` and `afconvert`.
//
//   main <db> <models dir app-data root> <clip dir> [model name]

final class Collector: EventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var seen: [(String, String)] = []
    func onEvent(name: String, payloadJson: String) {
        lock.lock(); seen.append((name, payloadJson)); lock.unlock()
    }
    func count(_ name: String) -> Int {
        lock.lock(); defer { lock.unlock() }
        return seen.filter { $0.0 == name }.count
    }
    func last(_ name: String) -> String? {
        lock.lock(); defer { lock.unlock() }
        return seen.last { $0.0 == name }?.1
    }
    func wait(_ name: String, count n: Int, seconds: Double) async -> Bool {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if count(name) >= n { return true }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        return count(name) >= n
    }
}

var failures = 0
func check(_ condition: Bool, _ what: String) {
    if condition { print("ok   \(what)") } else { print("FAIL \(what)"); failures += 1 }
}

func normalised(_ s: String) -> String {
    String(s.lowercased().filter { $0.isLetter || $0.isNumber || $0.isWhitespace })
}
func hasWords(_ text: String) -> Bool {
    let n = normalised(text)
    return ["budget", "thursday", "maria", "meeting"].allSatisfy { n.contains($0) }
}

/// 16 kHz mono 16-bit samples of a WAV file.
func wavSamples(_ path: String) -> [Float] {
    let data = try! Data(contentsOf: URL(fileURLWithPath: path))
    var offset = 12
    while offset + 8 <= data.count {
        let id = String(decoding: data[offset..<offset + 4], as: UTF8.self)
        let size = Int(data[offset + 4]) | Int(data[offset + 5]) << 8 | Int(data[offset + 6]) << 16 | Int(data[offset + 7]) << 24
        if id == "data" {
            let body = data[(offset + 8)..<min(data.count, offset + 8 + size)]
            return stride(from: body.startIndex, to: body.endIndex - 1, by: 2).map {
                Float(Int16(bitPattern: UInt16(body[$0]) | UInt16(body[$0 + 1]) << 8)) / 32768
            }
        }
        offset += 8 + size + (size & 1)
    }
    fatalError("no data chunk in \(path)")
}

func sqlite(_ db: String, _ sql: String) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/sqlite3")
    p.arguments = [db, sql]
    try! p.run()
    p.waitUntilExit()
}

let args = CommandLine.arguments
let dbPath = args[1]
let clips = args[3]
let model: String? = args.count > 4 ? args[4] : nil

do {
    let core = try await openCore(dbPath: dbPath)
    let events = Collector()
    core.setEventListener(listener: events)

    var status = core.speechEngineStatus()
    check(status.available, "the engine is compiled into this build (backend \(status.backend))")
    check(!status.enabled, "it is not enabled until asked")
    status = try await core.speechEngineEnable(model: model)
    check(status.enabled && status.modelPresent, "enabled, and a speech model is on the device (\(status.detail))")

    // 1. A file straight through the engine, both formats.
    let wav = try await core.speechTranscribeFile(path: "\(clips)/clip16k.wav", language: "en", model: model)
    print("wav: \"\(wav.text)\"")
    print(String(format: "wav: %.1f s of audio in %.2f s (decode, speech detection, model load, transcribe) = %.2fx real time on %@", wav.audioSeconds, wav.elapsedSeconds, wav.realtimeFactor, wav.backend))
    check(hasWords(wav.text), "the 16 kHz wav comes back as words")
    let m4a = try await core.speechTranscribeFile(path: "\(clips)/clip.m4a", language: "en", model: model)
    print("m4a: \"\(m4a.text)\"")
    check(hasWords(m4a.text), "the AAC m4a is decoded and resampled and comes back as words")
    let warm = try await core.speechTranscribeFile(path: "\(clips)/clip16k.wav", language: "en", model: model)
    print(String(format: "warm (model already loaded): %.2f s for %.1f s of audio = %.2fx real time", warm.elapsedSeconds, warm.audioSeconds, warm.realtimeFactor))

    // 2. A live take: the clip pushed as the microphone would, in 100 ms pieces.
    let speech = wavSamples("\(clips)/clip16k.wav")
    try core.recordingStart(title: "Live clip")
    var i = 0
    while i < speech.count {
        core.recordingPushAudio(samples: Array(speech[i..<min(i + 1_600, speech.count)]))
        i += 1_600
    }
    core.recordingPushAudio(samples: [Float](repeating: 0, count: 16_000 * 2))
    for _ in 0..<600 where core.recordingState().lineCount < 1 { try await Task.sleep(nanoseconds: 100_000_000) }
    let live = try await core.recordingStop()
    guard let liveId = live.meetingId else { fatalError("no live meeting") }
    let liveView = try await core.session(meetingId: liveId)
    let liveText = liveView.lines.map { $0.text }.joined(separator: " ")
    print("live: \"\(liveText)\"")
    check(hasWords(liveText), "a live take is transcribed by the engine and saved (\(liveView.lines.count) line(s))")
    check(liveView.lines.contains { $0.confidence != nil }, "the lines carry the engine's own confidence")
    check(events.count("transcript-update") >= 1, "transcript-update was emitted while recording")

    // 3. Import audio: progress events, then a session with the words.
    let imported = try await core.importStart(request: ImportStart(
        sourcePath: "\(clips)/clip.m4a", title: "Imported clip", language: "en", model: model, provider: nil, tag: nil, date: nil))
    let importedView = try await core.session(meetingId: imported.meetingId)
    let importedText = importedView.lines.map { $0.text }.joined(separator: " ")
    print("import: \"\(importedText)\"")
    check(hasWords(importedText), "an imported m4a is transcribed (\(imported.segmentsCount) line(s))")
    check(events.count("import-progress") >= 4 && events.count("import-complete") == 1, "import progress and completion were emitted (\(events.count("import-progress")) progress events)")

    // 4. Transcribe the rest: a long recording whose transcript stops early.
    let long = try await core.importStart(request: ImportStart(
        sourcePath: "\(clips)/long16k.wav", title: "Long clip", language: "en", model: model, provider: nil, tag: nil, date: nil))
    let longFull = try await core.session(meetingId: long.meetingId)
    check(longFull.lines.count >= 2, "the long recording has lines from both halves (\(longFull.lines.count))")
    sqlite(dbPath, "DELETE FROM transcripts WHERE meeting_id='\(long.meetingId)' AND audio_start_time > 15; UPDATE meetings SET transcription_covered_until=NULL WHERE id='\(long.meetingId)';")
    var info = try await core.processingInfo(meetingId: long.meetingId)
    check(info.partial, "with the second half missing the transcript is partial")
    let beforeRest = events.count("retranscription-complete")
    try await core.transcribeRest(meetingId: long.meetingId)
    check(events.count("retranscription-complete") == beforeRest + 1, "transcribe the rest finished and said so")
    let restView = try await core.session(meetingId: long.meetingId)
    let restText = restView.lines.map { $0.text }.joined(separator: " ")
    print("rest: \"\(restText)\"")
    check(restView.lines.count == longFull.lines.count && normalised(restText).contains("daniel") && normalised(restText).contains("hiring") && restView.lines.contains { ($0.t ?? 0) > 15 }, "the rest was appended after the first half (\(restView.lines.count) line(s))")
    info = try await core.processingInfo(meetingId: long.meetingId)
    check(!info.partial, "the transcript now reaches the end")
    check(restView.lines.first?.id == longFull.lines.first?.id || restView.lines.contains { $0.id == longFull.lines.first!.id }, "existing lines kept their ids")

    // 5. Transcribe again: the whole transcript is replaced.
    let beforeAgain = events.count("retranscription-complete")
    try await core.retranscribe(meetingId: long.meetingId, language: "en")
    check(await events.wait("retranscription-complete", count: beforeAgain + 1, seconds: 180), "transcribe again finished")
    let again = try await core.session(meetingId: long.meetingId)
    let againText = again.lines.map { $0.text }.joined(separator: " ")
    check(hasWords(againText) && normalised(againText).contains("daniel") && again.lines.allSatisfy { !longFull.lines.map { $0.id }.contains($0.id) }, "the transcript was replaced by a fresh one (\(again.lines.count) line(s))")
    check(events.count("retranscription-progress") >= 3, "progress events were emitted")
    check(events.count("retranscription-error") == 0, "no errors were emitted")

    // 6. Failures are plain.
    do { try await core.retranscribe(meetingId: "no-such-session", language: nil); check(false, "an unknown session is refused") }
    catch { check(true, "an unknown session is refused (\(error))") }
} catch {
    print("failed: \(error)")
    exit(1)
}
if failures > 0 { print("\(failures) FAILED"); exit(1) }
print("speech harness: all checks passed")
