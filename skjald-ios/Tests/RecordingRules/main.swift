import Foundation

// Checks the pure recording rules (Sources/Features/Recording/RecordingRules.swift) against the
// values the web app's tests and code give. Run with scripts/test-recording-rules.sh.

var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String, line: Int = #line) {
    if actual != expected {
        failures += 1
        print("FAIL line \(line): \(what): got \(actual), expected \(expected)")
    }
}
func expectClose(_ actual: Double, _ expected: Double, _ what: String, tolerance: Double = 0.001, line: Int = #line) {
    if abs(actual - expected) > tolerance {
        failures += 1
        print("FAIL line \(line): \(what): got \(actual), expected \(expected) ± \(tolerance)")
    }
}

// The meeting target during the room check
expect(StartTargetLifetime.isFresh(age: 119, armed: false), true, "a target 2 minutes old minus a second is kept")
expect(StartTargetLifetime.isFresh(age: 121, armed: false), false, "an idle target older than 2 minutes is dropped")
expect(StartTargetLifetime.isFresh(age: 180, armed: true), true, "a target is held through a 3 minute mic check")
expect(StartTargetLifetime.isFresh(age: 3600, armed: true), true, "an armed check holds the target however long it runs")

// Clock
expect(RecordingClock.format(0), "00:00", "zero")
expect(RecordingClock.format(761.9), "12:41", "minutes")
expect(RecordingClock.format(3761), "1:02:41", "hours")
expect(RecordingClock.format(-5), "00:00", "negative")
expect(RecordingClock.spoken(9), "9 seconds", "seconds")
expect(RecordingClock.spoken(1), "1 second", "one second")
expect(RecordingClock.spoken(724), "12 minutes 4 seconds", "minutes and seconds")
expect(RecordingClock.spoken(3720), "1 hour 2 minutes", "hour, seconds dropped")
expect(RecordingClock.spoken(0), "0 seconds", "zero")
expect(RecordingClock.minuteAnnouncement(59), "", "under a minute")
expect(RecordingClock.minuteAnnouncement(125), "Recording, 2 minutes", "per minute")

// Face
expect(RecordingFaceRules.statusLabel(paused: false, interrupted: false), "Recording", "status")
expect(RecordingFaceRules.statusLabel(paused: true, interrupted: false), "Paused", "status paused")
expect(RecordingFaceRules.statusLabel(paused: true, interrupted: true), "Paused by a call", "status call")
expect(RecordingFaceRules.statusLabel(paused: false, interrupted: false, checking: true), "Room check", "status while the room is checked")
expect(RecordingFaceRules.statusLabel(paused: true, interrupted: false, checking: true), "Room check", "the check has no pause")
expect(RecordingFaceRules.markHint(0), "Tap the wave to mark a moment", "hint 0")
expect(RecordingFaceRules.markHint(1), "1 moment marked", "hint 1")
expect(RecordingFaceRules.markHint(3), "3 moments marked", "hint 3")
expect(RecordingFaceRules.hintLine(count: 0, coach: true), "Tap the wave to mark a moment", "coach on the first take")
expect(RecordingFaceRules.hintLine(count: 0, coach: false), nil, "no coach after the first take")
expect(RecordingFaceRules.hintLine(count: 2, coach: false), "2 moments marked", "count outlives the coach")
expect(RecordingFaceRules.hintLine(count: 1, coach: true), "1 moment marked", "count replaces the coach")
let first = RecordingFaceRules.advanceLines(previous: "", current: "", incoming: "Hej")
expect(first.previous, "", "first line has no previous")
expect(first.current, "Hej", "first line is current")
let second = RecordingFaceRules.advanceLines(previous: first.previous, current: first.current, incoming: " Farvel ")
expect(second.previous, "Hej", "previous moves up")
expect(second.current, "Farvel", "current is trimmed")
let quiet = RecordingFaceRules.advanceLines(previous: "Hej", current: "Farvel", incoming: "")
expect(quiet.previous, "Hej", "a quiet moment keeps previous")
expect(quiet.current, "Farvel", "a quiet moment keeps current")
let repeated = RecordingFaceRules.advanceLines(previous: "Hej", current: "Farvel", incoming: "Farvel")
expect(repeated.previous, "Hej", "a repeat changes nothing")
// 6 + ((floor(12.9)*7 + 2*23) % 88) = 6 + ((84 + 46) % 88) = 6 + 42
expect(RecordingFaceRules.markPinX(t: 12.9, index: 2), 48, "pin x")
expect(RecordingFaceRules.hearingLabel([], where: "on device"), "on device", "hearing none")
expect(RecordingFaceRules.hearingLabel(["da", "en"], where: "on device"), "DA · EN · on device", "hearing")

// Language
expect(MeetingLanguage.names(["da"]), "Danish", "one")
expect(MeetingLanguage.names(["da", "en"]), "Danish and English", "two")
expect(MeetingLanguage.names(["da", "en", "de"]), "Danish, English and German", "three")
expect(MeetingLanguage.names(["sv"]), "SV", "unknown")
expect(MeetingLanguage.auto.sub(heard: []), "Follows whoever speaks.", "auto sub")
expect(MeetingLanguage.auto.sub(heard: ["da"]), "Follows whoever speaks. Now hearing Danish.", "auto sub heard")
expect(MeetingLanguage.shown(choice: .auto, heard: ["da"]), ["da"], "shown auto")
// hviske no longer forces the meeting to Danish: every language is offered and the meeting starts as the Settings language
expect(MeetingLanguage.startsAs(), .auto, "starts as auto-detect by default")
expect(MeetingLanguage.da.sub(heard: []), "Everything is read as Danish.", "Danish sub")
expect(MeetingLanguage.en.sub(heard: []), "Everything is read as English.", "English sub")
expect(MeetingLanguage.de.sub(heard: []), "Everything is read as German.", "German sub")
expect(MeetingLanguage.shown(choice: .de, heard: ["da"]), ["de"], "shown chosen")

// The meeting starts as the language chosen in Settings > Language
expect(MeetingLanguage.startsAs(spoken: "da"), .da, "spoken Danish starts Danish")
expect(MeetingLanguage.startsAs(spoken: "en"), .en, "spoken English starts English even with hviske installed")
expect(MeetingLanguage.startsAs(spoken: "auto"), .auto, "auto stays auto")
expect(MeetingLanguage.startsAs(spoken: "xx"), .auto, "an unknown value is auto")

// Who reads the meeting: the small mono label, every language x every engine
expect(SpeechRoute.label(language: .da, engine: "hviske"), "DA \u{00B7} hviske", "Danish by hviske")
expect(SpeechRoute.label(language: .auto, engine: "hviske"), "DA \u{00B7} hviske", "hviske reads Danish whatever the menu says")
expect(SpeechRoute.label(language: .en, engine: "localWhisper"), "EN \u{00B7} Whisper", "English by Whisper")
expect(SpeechRoute.label(language: .de, engine: "Whisper"), "DE \u{00B7} Whisper", "German by Whisper")
expect(SpeechRoute.label(language: .da, engine: "localWhisper"), "DA \u{00B7} Whisper", "Danish by Whisper when hviske is off or missing")
expect(SpeechRoute.label(language: .auto, engine: "localWhisper"), "AUTO \u{00B7} Whisper", "auto by Whisper")
for language in MeetingLanguage.allCases {
    expect(SpeechRoute.label(language: language, engine: "parakeet"), "AUTO \u{00B7} Parakeet", "Parakeet always says AUTO (\(language))")
    expect(SpeechRoute.ignoresLanguage(engine: "parakeet"), true, "Parakeet ignores the language")
    expect(SpeechRoute.ignoresLanguage(engine: "localWhisper"), false, "Whisper takes it")
}
expect(SpeechRoute.spoken(language: .da, engine: "hviske"), "Read in Danish by hviske", "VoiceOver Danish")
expect(SpeechRoute.spoken(language: .en, engine: "localWhisper"), "Read in English by Whisper", "VoiceOver English")
expect(SpeechRoute.spoken(language: .auto, engine: "localWhisper"), "Language detected automatically, read by Whisper", "VoiceOver auto")
expect(SpeechRoute.spoken(language: .de, engine: "parakeet"), "Language detected automatically, read by Parakeet", "VoiceOver Parakeet")
expect(MeetingLanguage.parakeetFooter, "Parakeet always detects the language by itself, so this choice does not change how it is read.", "Parakeet note")
expect(MeetingLanguage.allCases.count, 4, "all four languages are still offered")

// Getting ready: the screen says what it is waiting for, and that nothing is being recorded
expect(RecordingStartCopy.lines(engine: "hviske").title, "Loading Danish speech recognition", "hviske is named")
expect(RecordingStartCopy.lines(engine: "parakeet").title, "Loading speech recognition", "parakeet is not called Danish")
expect(RecordingStartCopy.lines(engine: nil).title, "Getting ready", "nothing to load")
expect(RecordingStartCopy.lines(engine: "whisper").title, "Getting ready", "loads with the take")
for engine in ["hviske", "parakeet", nil, "whisper"] as [String?] {
    expect(RecordingStartCopy.lines(engine: engine).detail.contains("Nothing is being recorded yet"), true, "every state says nothing is recorded yet")
}

// Consent
var list: [ConsentParticipantState] = []
list = RecordingConsentRules.add(list, "  Mette   Jensen ")
list = RecordingConsentRules.add(list, "mette jensen")
list = RecordingConsentRules.add(list, "   ")
expect(list.map(\.name), ["Mette Jensen"], "add dedupes and normalises")
list = RecordingConsentRules.add(list, "Jonas")
expect(RecordingConsentRules.confirm(strict: false, participants: []), .init(label: "Record", enabled: true), "not strict confirms the act")
expect(RecordingConsentRules.confirm(strict: true, participants: []), .init(label: "Add who is in the room", enabled: false), "strict empty")
expect(RecordingConsentRules.confirm(strict: true, participants: list), .init(label: "0 of 2 agreed", enabled: false), "strict none")
list = RecordingConsentRules.toggle(list, "METTE JENSEN")
expect(RecordingConsentRules.confirm(strict: true, participants: list), .init(label: "1 of 2 agreed", enabled: false), "strict one")
list = RecordingConsentRules.toggle(list, "Jonas")
expect(RecordingConsentRules.confirm(strict: true, participants: list), .init(label: "Record", enabled: true), "strict all")
expect(RecordingConsentRules.remove(list, "jonas").count, 1, "remove")
expect(RecordingConsentRules.seed(list, ["Anna"]).count, 2, "seed keeps a hand-made list")
expect(RecordingConsentRules.seed([], ["Anna", "anna", "Bo"]).map(\.name), ["Anna", "Bo"], "seed from invite")
expect(RecordingConsentRules.announcementRequired(announce: false, strict: true), true, "strict forces it")
expect(RecordingConsentRules.announcementRequired(announce: false, strict: false), false, "off")
expect(RecordingConsentRules.holdWarning(strict: true, held: true), nil, "held")
expect(RecordingConsentRules.holdWarning(strict: true, held: false) != nil, true, "not held")
expect(RecordingConsentRules.holdWarning(strict: false, held: false), nil, "not strict")
expect(RecordingConsentRules.regions, ["DK", "DE", "FR"], "the chip offers Denmark, Germany, France")
expect(RecordingConsentRules.regionOptions(current: "DE"), ["DK", "DE", "FR"], "a known region adds no row")
expect(RecordingConsentRules.regionOptions(current: "SE"), ["DK", "DE", "FR", "SE"], "an unknown region gets a row to be marked on")
expect(RecordingConsentWording.for(region: "DE").label, "Deutschland", "the chip says the region's own name")
// Cancel: held (strict, nothing on disk) loses nothing; otherwise it counts what goes
expect(RecordingConsentRules.cancelLine(held: true, seconds: 754), "Cancel deletes nothing. No audio is kept until you press Record.", "held")
expect(RecordingConsentRules.cancelLine(held: false, seconds: 12.9), "Cancel deletes the 12 seconds recorded so far.", "live, whole seconds")
expect(RecordingConsentRules.cancelLine(held: false, seconds: 1.2), "Cancel deletes the 1 second recorded so far.", "live, singular")
expect(RecordingConsentRules.cancelLine(held: false, seconds: 0.4), "Cancel deletes the audio recorded so far.", "live, under a second")
expect(RecordingConsentRules.cancelLine(held: false, seconds: -3), "Cancel deletes the audio recorded so far.", "live, never negative")
expect(RecordingConsentRules.cancelNeedsConfirmation(held: true), false, "nothing to lose, no question")
expect(RecordingConsentRules.cancelNeedsConfirmation(held: false), true, "audio on disk, ask first")
let cancel = RecordingConsentRules.cancelConfirmation(seconds: 40)
expect(cancel.title, "Delete the recording so far?", "confirmation title")
expect(cancel.message, "Cancel deletes the 40 seconds recorded so far.", "confirmation says what goes")
expect(cancel.delete, "Delete", "destructive button")
expect(cancel.keep, "Keep recording", "the way back")
expect(RecordingConsentRules.ruleLine(region: "DE", strict: true), "In Germany everyone has to agree first. Tap each person as they say yes.", "rule DE")
expect(RecordingConsentRules.ruleLine(region: "SE", strict: false), "Tell people you are recording. Skjald keeps the record that you told them.", "rule fallback")
expect(RecordingConsentWording.for(region: "DK").text, "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.", "wording DK")
expect(RecordingConsentWording.for(region: "SE").language, "en", "wording fallback")

// Interruptions
expect(
    InterruptionCopy.notice(cause: .call, mac: false, deviceName: "iPhone", batteryLevel: nil, clock: "12:41").text,
    "A call came in. Recording paused itself at 12:41. Nothing was lost.", "call"
)
expect(
    InterruptionCopy.notice(cause: .battery, mac: false, deviceName: "iPhone", batteryLevel: 0.094, clock: "1:00").text,
    "The iPhone is at 9%. Recording continues. Plug in if you can.", "battery"
)
expect(InterruptionCopy.active(interruptedAt: 5, lowBattery: 0.1), .call, "call outranks")
expect(InterruptionCopy.active(interruptedAt: nil, lowBattery: 0.1), .battery, "battery")
expect(InterruptionCopy.active(interruptedAt: nil, lowBattery: nil), nil, "none")

// Notices
expect(RecordingNotices.storageLow(499 * 1024 * 1024), true, "storage low")
expect(RecordingNotices.storageLow(500 * 1024 * 1024), false, "storage ok")
expect(RecordingNotices.storageLow(nil), false, "storage unknown")
let s = RecordingNotices.storage(freeBytes: 300 * 1024 * 1024, device: "phone")
expect(s.title, "About 150 minutes left", "storage minutes at 2 MiB a minute (the real rate is 1.83)")
expect(s.body, "Recording stops when the phone is full. Free up 1.7 GB, or move older audio off the phone.", "storage body")
// Audio problems: the take is kept as far as it got, and the notice outranks every other
expect(AudioProblem.fromWriteFailure("disk_full"), .diskFull, "disk full reason")
expect(AudioProblem.fromWriteFailure("write_error"), .writeFailed, "other write reason")
expect(AudioProblem.fromWriteFailure(nil), .writeFailed, "no reason is a write failure")
expect(AudioProblem.diskFull.endsTheTake, true, "full disk ends the take")
expect(AudioProblem.micStopped.endsTheTake, false, "a silent microphone may come back")
let full = RecordingNotices.audioNotice(.diskFull, device: "phone")
expect(full.title, "Recording has stopped", "full title")
expect(full.body, "The phone is full, so no more audio can be saved. Everything up to this point is kept. Stop to save it, then free up space before the next meeting.", "full body")
expect(full.secondary, nil, "full has one button")
expect(RecordingNotices.audioNotice(.micStopped, device: "phone").secondary, "Keep waiting", "silent microphone can be waited out")
expect(RecordingNotices.current(recording: true, seconds: 8000, freeBytes: 1, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], transcriptionFailures: 3, audioProblem: .diskFull)?.kind, .audio, "audio first")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [.audio], audioProblem: .diskFull)?.kind, .audio, "a full disk cannot be dismissed")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [.audio], audioProblem: .micStopped)?.kind, nil, "a silent microphone can be waited out")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], audioProblem: .micStopped)?.kind, .audio, "silent microphone shows")
expect(RecordingNotices.current(recording: false, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], audioProblem: .diskFull), nil, "not recording")
expect(RecordingNotices.hardToHear([0.2, 0.3, 0.4, 0.9]), true, "noisy")
expect(RecordingNotices.hardToHear([0.2, 0.3, 0.9, 0.9]), false, "not noisy")
expect(RecordingNotices.hardToHear([nil, 0.2, 0.2, 0.2]), false, "needs four known")
expect(RecordingNotices.noisy(device: "phone").secondary, nil, "noisy has one button")
expect(RecordingNotices.long(batteryLevel: 0.5, device: "phone").body, "Battery is at 50%. Long recordings are saved in chunks, so nothing is lost if the phone dies.", "long")
expect(RecordingNotices.long(batteryLevel: nil, device: "phone").body, "Long recordings are saved in chunks, so nothing is lost if the phone dies.", "long no battery")
expect(RecordingNotices.longRecording(7200), true, "two hours")
expect(RecordingNotices.transcriptionStalled(2), false, "two errors are not a stall")
expect(RecordingNotices.transcriptionStalled(3), true, "three errors in a row")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], transcriptionFailures: 3)?.kind, .transcription, "stall notice shows")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [.transcription], transcriptionFailures: 3)?.kind, nil, "stall notice dismissed")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], transcriptionFailures: 0)?.kind, nil, "no errors, no notice")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], fallingBehind: true)?.kind, .fallingBehind, "running behind shows")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [.fallingBehind], fallingBehind: true)?.kind, nil, "running behind dismissed")
expect(RecordingNotices.current(recording: true, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], transcriptionFailures: 3, fallingBehind: true)?.kind, .transcription, "a stalled transcript comes before running behind")
expect(RecordingNotices.current(recording: false, seconds: 10, freeBytes: nil, confidences: [], device: "phone", batteryLevel: nil, dismissed: [], fallingBehind: true)?.kind, nil, "no notice when not recording")
expect(RecordingNotices.current(recording: true, seconds: 8000, freeBytes: 1, confidences: [], device: "phone", batteryLevel: nil, dismissed: [])?.kind, .storage, "storage first")
expect(RecordingNotices.current(recording: true, seconds: 8000, freeBytes: 1, confidences: [], device: "phone", batteryLevel: nil, dismissed: [.storage])?.kind, .long, "then long")
expect(RecordingNotices.current(recording: false, seconds: 8000, freeBytes: 1, confidences: [], device: "phone", batteryLevel: nil, dismissed: []), nil, "not recording")

// Processing
expect(ProcessingRules.writeUpLineIndex(transcribing: true, elapsedSeconds: 100, estimateSeconds: 10), 0, "listening")
expect(ProcessingRules.writeUpLineIndex(transcribing: false, elapsedSeconds: 1, estimateSeconds: 10), 1, "writing")
expect(ProcessingRules.writeUpLineIndex(transcribing: false, elapsedSeconds: 8, estimateSeconds: 10), 2, "almost")
expect(ProcessingRules.writeUpLineIndex(transcribing: false, elapsedSeconds: 8, estimateSeconds: 0), 1, "no estimate")
expect(ProcessingRules.stopLineIndex(saving: true), 1, "saving")
expect(ProcessingRules.caption(clock: "48:12", device: "phone"), "48:12 · on this phone", "caption")
expect(ProcessingRules.caption(clock: "48:12", device: "iPad", place: .cloud), "48:12 · in Skjald Cloud", "cloud caption")
expect(ProcessingRules.caption(clock: "48:12", device: "phone", place: .undecided), "48:12", "undecided caption says nothing about where")
let cloudOn = WritePlace.resolve(chosen: "cloud", effective: "cloud", available: true)
expect(cloudOn, .cloud, "cloud")
expect(WritePlace.resolve(chosen: "cloud_only", effective: "cloud", available: true), .cloud, "cloud only, connected")
expect(WritePlace.resolve(chosen: "cloud_only", effective: "device", available: false), .waitingForCloud, "cloud only, not signed in: waits on the device")
expect(WritePlace.resolve(chosen: "device", effective: "device", available: true), .device, "device")
expect(WritePlace.resolve(chosen: "ask", effective: "device", available: true), .undecided, "ask, not answered")
expect(WritePlace.resolve(chosen: "ask", effective: "device", available: true, meetingChoice: true), .cloud, "ask, yes")
expect(WritePlace.resolve(chosen: "ask", effective: "device", available: true, meetingChoice: false), .device, "ask, keep on phone")
expect(WritePlace.resolve(chosen: "ask", effective: "device", available: false, meetingChoice: true), .device, "ask but signed out")
expect(WritePlace.resolve(chosen: "cloud_only", effective: "device", available: false), .waitingForCloud, "cloud only, not signed in: waits for Cloud")
expect(WritePlace.waitingForCloud.chipPlace, "waiting for Skjald Cloud", "waiting chip")
expect(WritePlace.waitingForCloud.captionPlace(device: "phone"), nil, "waiting says nothing about where it is written")
expect(WritePlace.resolve(chosen: "cloud", effective: "device", available: false), .device, "cloud, not connected: the device")
expect(RecordingRules.recordsOnlyForCloud(chosen: "cloud_only", modelPresent: true), true, "cloud only records only")
expect(RecordingRules.recordsOnlyForCloud(chosen: "cloud", modelPresent: false), true, "cloud without a model records only")
expect(RecordingRules.recordsOnlyForCloud(chosen: "cloud", modelPresent: true), false, "cloud with a model keeps its live transcript")
expect(RecordingRules.recordsOnlyForCloud(chosen: "ask", modelPresent: false), false, "ask each time")
expect(WritePlace.cloud.chipPlace, "write-up in Cloud", "cloud chip")
expect(WritePlace.device.chipPlace, "on device", "device chip")
expect(WritePlace.undecided.chipPlace, "on device for now", "ask chip")
expect(RecordingFaceRules.hearingLabel(["da"], where: WritePlace.cloud.chipPlace), "DA · write-up in Cloud", "cloud chip with language")
for place in [WritePlace.cloud] {
    expect(place.chipPlace.contains("on device"), false, "a Cloud take never says on device")
    expect(place.captionPlace(device: "phone")?.contains("on this") ?? false, false, "a Cloud caption never says on this phone")
}
expect(ProcessingRules.outcomeFailedNote(nil), "The outcome could not be written. The recording and the transcript are kept.", "failed")
expect(ProcessingRules.outcomeFailedNote("boom"), "The outcome could not be written: something went wrong. The recording and the transcript are kept.", "failed with an unknown reason")
expect(ProcessingRules.outcomeFailedNote("Unable to create the llama context (n_ctx 4096)"), "The outcome could not be written: the phone ran out of memory. The recording and the transcript are kept.", "failed out of memory")
expect(ProcessingRules.outcomeFailedNote("Could not reach Skjald Cloud: offline"), "The outcome could not be written: the connection failed. The recording and the transcript are kept.", "failed offline")
expect(ProcessingRules.outcomeFailedNote("The speech model is not on this device (/models/x.bin)"), "The outcome could not be written: the speech model is not ready. The recording and the transcript are kept.", "failed without a model")
expect(ProcessingRules.outcomeFailedNote("No space left on device (os error 28)"), "The outcome could not be written: the phone has no space left. The recording and the transcript are kept.", "failed with no space")
expect(FailureText.after(nil), "", "no reason adds nothing")
expect(FailureText.after("   "), "", "a blank reason adds nothing")
expect(FailureText.clause(nil), "something went wrong", "a plain line even with no reason")
expect(ProcessingRules.waitsForSpeechModel(error: "There is no transcript to write an outcome from yet", modelPresent: false), true, "no transcript and no model waits")
expect(ProcessingRules.waitsForSpeechModel(error: "the speech model is not ready", modelPresent: false), true, "the plain line still waits")
expect(ProcessingRules.waitsForSpeechModel(error: "There is no transcript to write an outcome from yet", modelPresent: true), false, "no transcript with the model is a real failure")
expect(ProcessingRules.waitsForSpeechModel(error: "boom", modelPresent: false), false, "another error is not waiting")
expect(ProcessingRules.waitsForSpeechModel(error: nil, modelPresent: false), false, "no error is not waiting")
expect(ProcessingRules.waitingForModelNote(device: "iPad"), "Your recording is safe on this iPad. It is written up once the speech model has finished downloading; you can leave the app.", "waiting note")
expect(ProcessingRules.unfinishedTitle(transcribedUntil: 31 * 60 + 5), "The write-up stopped 31 minutes in. Your recording is whole.", "unfinished")
expect(ProcessingRules.unfinishedTitle(transcribedUntil: 61), "The write-up stopped 1 minute in. Your recording is whole.", "unfinished singular")
expect(ProcessingRules.unfinishedTitle(transcribedUntil: 20), "The write-up stopped early. Your recording is whole.", "unfinished early")
expect(ProcessingRules.unfinishedBody(reason: "out of memory", device: "phone"), "The phone ran low on memory. Try again when it is idle, or read what you have.", "memory")
expect(ProcessingRules.unfinishedBody(reason: "device went to sleep", device: "phone"), "The phone went to sleep before it finished. Try again while it stays awake, or read what you have.", "sleep")
expect(ProcessingRules.unfinishedBody(reason: "model exploded", device: "phone"), "The transcriber stopped before the end. Try again, or read what you have.", "other")
expect(ProcessingRules.readPartialLabel(transcribedUntil: 31 * 60), "Read 31 min", "read")
expect(ProcessingRules.readPartialLabel(transcribedUntil: 10), "Read what I have", "read short")

// Audio session activation ("Session activation failed")
typealias Activation = AudioSessionActivation
expect(Activation.insufficientPriority, 561017449, "'!pri', the code in the report")
expect(Activation.cannotInterruptOthers, 560557684, "'!int'")
let pri = Activation.insufficientPriority, int = Activation.cannotInterruptOthers
expect(Activation.decide(code: pri, inCall: true, foreground: true, attempt: 0), .inCall, "a call wins, no retry")
expect(Activation.decide(code: pri, inCall: false, foreground: true, attempt: 0), .retry, "priority: a brief retry")
expect(Activation.decide(code: pri, inCall: false, foreground: true, attempt: 1), .retry, "priority: second retry")
expect(Activation.decide(code: pri, inCall: false, foreground: true, attempt: 2), .microphoneBusy, "priority, retried: something has the microphone")
expect(Activation.decide(code: pri, inCall: false, foreground: false, attempt: 2), .microphoneBusy, "priority in the background: the same")
expect(Activation.decide(code: int, inCall: true, foreground: false, attempt: 5), .inCall, "a call wins in the background too")
expect(Activation.decide(code: int, inCall: false, foreground: false, attempt: 0), .retry, "still coming forward: retry")
expect(Activation.decide(code: int, inCall: false, foreground: false, attempt: 7), .retry, "last background retry")
expect(Activation.decide(code: int, inCall: false, foreground: false, attempt: 8), .notOnScreen, "never came forward")
expect(Activation.decide(code: int, inCall: false, foreground: true, attempt: 0), .retry, "foreground: a brief retry")
expect(Activation.decide(code: int, inCall: false, foreground: true, attempt: 2), .microphoneBusy, "foreground, retried: another app")
expect(Activation.decide(code: 1718449215, inCall: false, foreground: true, attempt: 0), .other, "another code passes through")
expect(Activation.decide(code: 1718449215, inCall: true, foreground: false, attempt: 0), .other, "another code, even in a call")
expect(Activation.message(.inCall, device: "phone"), "A call is in progress on this phone. Skjald can't record while the call has the microphone. End the call, then try again.", "in call")
expect(Activation.message(.inCall, device: "iPad"), "A call is in progress on this iPad. Skjald can't record while the call has the microphone. End the call, then try again.", "in call, iPad")
expect(Activation.message(.microphoneBusy, device: "phone"), "A call or another app is using the microphone. End it, then try again.", "busy")
expect(Activation.message(.notOnScreen, device: "phone"), "Skjald has to be on screen to start recording. Open it, then tap Record.", "not on screen")
expect(Activation.message(.retry, device: "phone"), nil, "retry has no message")
expect(Activation.message(.other, device: "phone"), nil, "other has no message")
expect(Double(Activation.backgroundRetries) * Activation.retryDelay, 2.0, "two seconds for the app to come forward")

// Consent announcement: a Cloud meeting shows one English line, a device meeting is today's wording.
let audioLine = "I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up."
let textLine = "I’m recording this meeting. If I send it to Skjald Cloud, the transcript text (not the audio) is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up."
// The CPO's ruling (2026-11-01): the region sentence ("stays on my machine") is hidden for a Cloud meeting by default.
expect(RecordingConsentWording.hidesRegionTextForCloud, true, "the region sentence is hidden for Cloud by default")
for region in ["DK", "DE", "FR", "SE"] {
    let device = RecordingConsentWording.for(region: region)
    expect(RecordingConsentWording.for(region: region, cloud: nil), device, "\(region): a device meeting is today's wording")
    expect(device.cloudLine, nil, "\(region): no Cloud line on a device meeting")
    expect(device.announced, device.text, "\(region): the record keeps today's text for a device meeting")
    for (send, line) in [(CloudSend.audio, audioLine), (CloudSend.text, textLine)] {
        let cloud = RecordingConsentWording.for(region: region, cloud: send)
        expect(cloud.text, "", "\(region) \(send): the region sentence is hidden")
        expect(cloud.label, device.label, "\(region) \(send): the label is untouched")
        expect(cloud.language, "en", "\(region) \(send): the card is English")
        expect(cloud.cloudLine, line, "\(region) \(send): the English line")
        expect(cloud.announced, line, "\(region) \(send): the record keeps the English line that was shown")
    }
}
expect(RecordingConsentWording.for(region: "DK").text, "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.", "DK text unchanged")
expect(RecordingConsentWording.for(region: "SE").language, "en", "English fallback")

// What leaves the phone, by where the write-up happens.
expect(RecordingRules.cloudSend(place: .device, recordsOnly: false, modelPresent: true), nil, "device: nothing leaves")
expect(RecordingRules.cloudSend(place: .device, recordsOnly: true, modelPresent: false), nil, "Cloud not connected is the device")
expect(RecordingRules.cloudSend(place: .cloud, recordsOnly: true, modelPresent: true), .audio, "Cloud only: the audio")
expect(RecordingRules.cloudSend(place: .cloud, recordsOnly: true, modelPresent: false), .audio, "Cloud without a model here: the audio")
expect(RecordingRules.cloudSend(place: .cloud, recordsOnly: false, modelPresent: true), .text, "Cloud with a model here: only the text")
expect(RecordingRules.cloudSend(place: .waitingForCloud, recordsOnly: true, modelPresent: false), .audio, "waiting for Cloud: the audio")
expect(RecordingRules.cloudSend(place: .undecided, recordsOnly: false, modelPresent: true), .text, "Ask each time with a model: the text")
expect(RecordingRules.cloudSend(place: .undecided, recordsOnly: false, modelPresent: false), .audio, "Ask each time with no model: the audio")

// Room capture: which microphone a room takes, the receiver it never takes, and the level meter.
expect(CaptureInputRules.kind(portType: "BuiltInMic"), .builtIn, "built-in")
expect(CaptureInputRules.kind(portType: "USBAudio"), .usb, "USB")
expect(CaptureInputRules.kind(portType: "BluetoothHFP"), .bluetooth, "Bluetooth HFP")
expect(CaptureInputRules.kind(portType: "BluetoothLE"), .bluetooth, "Bluetooth LE")
expect(CaptureInputRules.kind(portType: "HeadsetMic"), .wired, "headset")
expect(CaptureInputRules.kind(portType: "Receiver"), .other, "the receiver is not a room input")
expect(CaptureInputRules.kind(portType: "CarAudio"), .other, "car audio")
expect(CaptureInputRules.kind(portType: "BuiltInMic").label, "Built-in", "built-in label")
expect(CaptureInputRules.kind(portType: "USBAudio").label, "USB", "USB label")
expect(CaptureInputRules.kind(portType: "BluetoothHFP").label, "Bluetooth", "Bluetooth label")
expect(CaptureInputRules.isRoomInput(portType: "BuiltInMic"), true, "the built-in mic hears a room")
expect(CaptureInputRules.isRoomInput(portType: "USBAudio"), true, "a USB mic hears a room")
expect(CaptureInputRules.isRoomInput(portType: "BluetoothHFP"), true, "a Bluetooth mic hears a room")
expect(CaptureInputRules.isRoomInput(portType: "BluetoothLE"), true, "a Bluetooth LE mic hears a room")
expect(CaptureInputRules.isRoomInput(portType: "HeadsetMic"), true, "a wired mic hears a room")
expect(CaptureInputRules.isRoomInput(portType: "Receiver"), false, "the receiver never records a room")
expect(CaptureInputRules.isRoomInput(portType: "CarAudio"), false, "car audio is not a room")
// The session a room take runs in: play-and-record for playback and Bluetooth, measurement so the
// call voice processing stays out of the room.
expect(CaptureInputRules.room.category, "playAndRecord", "room category")
expect(CaptureInputRules.room.mode, "measurement", "room mode")
// The input route: a room input is left alone, the receiver is moved off, nothing is picked from nothing.
expect(CaptureInputRules.preferredIndex(current: "BuiltInMic", available: ["BuiltInMic", "USBAudio"]), nil, "a room input is left alone")
expect(CaptureInputRules.preferredIndex(current: "Receiver", available: ["Receiver", "BuiltInMic"]), 1, "the receiver gives way to the built-in mic")
expect(CaptureInputRules.preferredIndex(current: "CarAudio", available: ["CarAudio", "USBAudio"]), 1, "car audio gives way to a USB mic")
expect(CaptureInputRules.preferredIndex(current: nil, available: ["Receiver", "BluetoothHFP"]), 1, "no current input: the first room input")
expect(CaptureInputRules.preferredIndex(current: "Receiver", available: ["Receiver"]), nil, "nothing to pick when only the receiver exists")
expect(CaptureInputRules.preferredIndex(current: "HeadsetMic", available: ["HeadsetMic"]), nil, "a wired mic is a room input")
expect(CaptureInputRules.meterFill(peak: 0), 0, "silence is the foot of the meter")
expect(CaptureInputRules.meterFill(peak: 1), 1, "clipping is the top")
expect(CaptureInputRules.meterFill(peak: 2), 1, "past full is clamped")
expect(CaptureInputRules.meterFill(peak: -1), 0, "a negative peak is the foot")
expectClose(CaptureInputRules.meterFill(peak: 0.001), 0, "-60 dBFS is the foot")
// 0.5 is -6.02 dBFS: (60 - 6.02) / 60.
expectClose(CaptureInputRules.meterFill(peak: 0.5), 0.8997, "half scale sits near the top")
// 0.01 is -40 dBFS: 20 / 60.
expectClose(CaptureInputRules.meterFill(peak: 0.01), 0.3333, "a quiet room sits in the lower third")
var previousFill = -1.0
for peak in stride(from: Float(0.0001), through: 1, by: 0.1) {
    let fill = CaptureInputRules.meterFill(peak: peak)
    expect(fill >= previousFill, true, "the meter never falls while the peak grows")
    previousFill = fill
}

// The screen stays awake only while a take runs on the device.
expect(ScreenAwake.holds(takeInProgress: true, recordsOnDevice: true), true, "an on-device take holds the screen awake")
expect(ScreenAwake.holds(takeInProgress: true, recordsOnDevice: false), false, "a Cloud take only records and may sleep")
expect(ScreenAwake.holds(takeInProgress: false, recordsOnDevice: true), false, "no take, no hold")
expect(ScreenAwake.holds(takeInProgress: false, recordsOnDevice: false), false, "nothing to hold")

if failures == 0 { print("recording rules: all checks passed") } else { print("\(failures) FAILED"); exit(1) }
