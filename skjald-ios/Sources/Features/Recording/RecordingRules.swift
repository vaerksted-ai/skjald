import Foundation

// The small pure rules of the recording flow, ported one to one from the web app so the copy and
// the arithmetic cannot drift: frontend/src/components/ios/recording/recordingUi.tsx,
// lib/recordingFace.ts, lib/spokenDuration.ts, lib/meetingLanguage.ts, lib/consentFlow.ts,
// lib/consentWording.ts, lib/recordingNotices.ts, lib/interruptionCopy.ts.
// Every user-visible string is the web's, verbatim.

// MARK: - Screen awake

/// Whether the phone should be kept from auto-locking. Recording on the device runs the speech model on the GPU, and
/// iOS refuses GPU work to an app that is not in front, so a locked screen stops the live text and the person comes
/// back to a partial transcript (release review 02, "Locked-screen meetings"). Holding the screen awake keeps it going.
/// A Cloud meeting only records, needs no GPU and may sleep. The press of the side button still locks it: this only
/// stops the idle timer.
enum ScreenAwake {
    /// `takeInProgress`: a take is starting, live or being saved. `recordsOnDevice`: the speech runs on this phone.
    static func holds(takeInProgress: Bool, recordsOnDevice: Bool) -> Bool {
        takeInProgress && recordsOnDevice
    }
}

// MARK: - Clock and spoken duration

enum RecordingClock {
    /// "12:41", or "1:02:41" past an hour.
    static func format(_ totalSeconds: Double) -> String {
        let s = max(0, Int(totalSeconds.rounded(.down)))
        let h = s / 3600, m = (s % 3600) / 60, sec = s % 60
        func pad(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }
        return h > 0 ? "\(h):\(pad(m)):\(pad(sec))" : "\(pad(m)):\(pad(sec))"
    }

    /// "12 minutes 4 seconds", "1 hour 2 minutes", "9 seconds": said the way VoiceOver should read it.
    static func spoken(_ totalSeconds: Double) -> String {
        let total = max(0, Int(totalSeconds.rounded(.down)))
        let h = total / 3600, m = (total % 3600) / 60, s = total % 60
        func unit(_ n: Int, _ word: String) -> String { "\(n) \(word)\(n == 1 ? "" : "s")" }
        var parts: [String] = []
        if h > 0 { parts.append(unit(h, "hour")) }
        if m > 0 { parts.append(unit(m, "minute")) }
        // Seconds only until the first minute and below an hour: past that they are noise.
        if h == 0 && (s > 0 || parts.isEmpty) { parts.append(unit(s, "second")) }
        return parts.joined(separator: " ")
    }

    /// Nothing until a full minute has passed, then the elapsed time once per minute.
    static func minuteAnnouncement(_ totalSeconds: Double) -> String {
        let minutes = Int(max(0, totalSeconds) / 60)
        return minutes < 1 ? "" : "Recording, \(spoken(Double(minutes * 60)))"
    }
}

// MARK: - The meeting a Record was tapped for

enum StartTargetLifetime {
    /// A target older than this is dropped: a Record that never started must not title a later take.
    static let ttl: TimeInterval = 2 * 60
    /// `armed`: the take starts from the room check, which can run for minutes, so the target is held.
    static func isFresh(age: TimeInterval, armed: Bool) -> Bool { armed || age <= ttl }
}

// MARK: - The recording face

enum RecordingFaceRules {
    /// The status pill, top-left. Before the take it says what the screen is: the microphone is
    /// armed and its level runs, and nothing is recorded yet.
    static func statusLabel(paused: Bool, interrupted: Bool, checking: Bool = false) -> String {
        if checking { return "Room check" }
        if interrupted { return "Paused by a call" }
        return paused ? "Paused" : "Recording"
    }

    /// The hint under the live line.
    static func markHint(_ count: Int) -> String {
        if count <= 0 { return "Tap the wave to mark a moment" }
        return "\(count) \(count == 1 ? "moment" : "moments") marked"
    }

    /// The line under the wave: the count once a moment is marked; before that the coach mark, which
    /// is shown on the first recording ever only (`coach`); otherwise nothing.
    static func hintLine(count: Int, coach: Bool) -> String? {
        if count > 0 { return markHint(count) }
        return coach ? markHint(0) : nil
    }

    /// The two live lines: the new line moves the one on show up to "previous". An empty or repeated
    /// line changes nothing, so a quiet moment keeps both on screen.
    static func advanceLines(previous: String, current: String, incoming: String) -> (previous: String, current: String) {
        let next = incoming.trimmingCharacters(in: .whitespacesAndNewlines)
        if next.isEmpty || next == current { return (previous, current) }
        return (current, next)
    }

    /// Where marker number `index`, dropped `t` seconds in, is pinned along the wave, in percent
    /// (the prototype's spread: it keeps pins apart and off the edges rather than plotting time).
    static func markPinX(t: Double, index: Int) -> Double {
        6 + Double((Int(abs(t).rounded(.down)) * 7 + index * 23) % 88)
    }

    /// "DA · EN · on device": the languages heard so far (none yet: just where it runs).
    static func hearingLabel(_ languages: [String], where place: String) -> String {
        let codes = languages.map { $0.uppercased() }.joined(separator: " · ")
        return codes.isEmpty ? place : "\(codes) · \(place)"
    }
}

// MARK: - Where the write-up happens

/// Where a take's write-up (the outcome) is made, as the core reports it (`cloudProcessOn`: `chosen`,
/// `effective`, `available`; `cloudMeetingChoice` for one meeting).
///
/// The app transcribes live on the phone in every mode (it does not arm the core's Cloud-only recording),
/// so what differs is the write-up: `skjald-core/src/cloud/jobs.rs` `route_write` sends a transcript's text
/// to Cloud (`CloudRewrite`), or the audio when the take has no lines (`CloudJob`).
enum RecordingRules {
    /// Whether the next take is only recorded and goes to Skjald Cloud (or waits for it) instead of being heard here:
    /// Cloud only always (no model is needed), Cloud when no speech model is on the phone. Cloud with a model here
    /// keeps its live transcript and is written up from the text.
    static func recordsOnlyForCloud(chosen: String, modelPresent: Bool) -> Bool {
        chosen == "cloud_only" || (chosen == "cloud" && !modelPresent)
    }

    /// What leaves the phone when the take goes to Skjald Cloud, for the announcement; nil when nothing does.
    /// The audio goes when the take is only recorded (`recordsOnly`) or has no speech model here to make lines
    /// (`route_write`'s `CloudJob`); otherwise the live transcript is written up from its text. An undecided
    /// "Ask each time" and a Cloud that is waiting to be reachable both count as going: the announcement's
    /// line is a conditional ("If I send it to Skjald Cloud"), so it is never untrue.
    static func cloudSend(place: WritePlace, recordsOnly: Bool, modelPresent: Bool) -> CloudSend? {
        if place == .device { return nil }
        return recordsOnly || !modelPresent ? .audio : .text
    }
}

enum WritePlace: Equatable {
    /// The model on this device.
    case device
    /// Skjald Cloud.
    case cloud
    /// "Ask each time" and this meeting has not been answered yet.
    case undecided
    /// Cloud only, and Cloud cannot be reached or used right now: the recording is kept and sent when it can be.
    case waitingForCloud

    /// `meetingChoice` is the answer stored on one meeting (`true` is Cloud); nil when there is none or
    /// there is no meeting yet (during the take). Cloud that is not connected is the device, as in the core.
    static func resolve(chosen: String, effective: String, available: Bool, meetingChoice: Bool? = nil) -> WritePlace {
        guard available else { return chosen == "cloud_only" ? .waitingForCloud : .device }
        if chosen == "ask" {
            guard let meetingChoice else { return .undecided }
            return meetingChoice ? .cloud : .device
        }
        return effective == "cloud" ? .cloud : .device
    }

    /// The end of the recording chip ("DA · EN · on device"). Only the write-up is named when it leaves the
    /// phone: the words are still heard here, so "on device" alone would be wrong for a Cloud take.
    var chipPlace: String {
        switch self {
        case .device: return "on device"
        case .cloud: return "write-up in Cloud"
        case .undecided: return "on device for now"
        case .waitingForCloud: return "waiting for Skjald Cloud"
        }
    }

    /// The end of the Processing caption ("48:12 · on this phone"); nil says nothing about where.
    func captionPlace(device: String) -> String? {
        switch self {
        case .device: return "on this \(device)"
        case .cloud: return "in Skjald Cloud"
        case .undecided, .waitingForCloud: return nil
        }
    }
}

// MARK: - Language of this meeting

enum MeetingLanguage: String, CaseIterable, Identifiable {
    case auto, da, en, de
    var id: String { rawValue }

    var label: String {
        switch self {
        case .auto: return "Auto-detect"
        case .da: return "Dansk"
        case .en: return "English"
        case .de: return "Deutsch"
        }
    }

    /// Settings > Language: the language people speak in meetings is where each recording starts. (Danish speech
    /// recognition no longer forces the meeting to Danish: the language picks the engine, see `SpeechRoute`.)
    static func startsAs(spoken: String = "auto") -> MeetingLanguage {
        MeetingLanguage(rawValue: spoken) ?? .auto
    }

    func sub(heard: [String]) -> String {
        switch self {
        case .auto:
            return heard.isEmpty ? "Follows whoever speaks." : "Follows whoever speaks. Now hearing \(MeetingLanguage.names(heard))."
        case .da: return "Everything is read as Danish."
        case .en: return "Everything is read as English."
        case .de: return "Everything is read as German."
        }
    }

    static let footer = "Applies from now on. What was already said keeps its language. The outcome language is set in Settings."

    /// Under the menu when Parakeet is the speech engine: it never takes a language.
    static let parakeetFooter = "Parakeet always detects the language by itself, so this choice does not change how it is read."

    private static let known = ["da": "Danish", "en": "English", "de": "German"]

    /// "Danish", "Danish and English", "Danish, English and German"; an unknown code stays as written.
    static func names(_ codes: [String]) -> String {
        let names = codes.map { known[$0.lowercased()] ?? $0.uppercased() }
        if names.count <= 1 { return names.joined() }
        return names.dropLast().joined(separator: ", ") + " and " + (names.last ?? "")
    }

    /// The codes the status label shows: the one chosen, or (Auto-detect) the ones heard.
    static func shown(choice: MeetingLanguage, heard: [String]) -> [String] {
        choice == .auto ? heard : [choice.rawValue]
    }
}

// MARK: - Who reads the meeting

/// Which speech engine reads a meeting, as the small mono label on the recording screen says it. The rule itself is the
/// core's (`skjald-core/src/engines/routing.rs`, `enginesRoutePreview`); this is the same wording, so the label can be drawn
/// before the core has answered and the harness can check it.
enum SpeechRoute {
    /// "DA · hviske", "EN · Whisper", "AUTO · Whisper". Parakeet always says AUTO, since it ignores the language.
    /// `engine` is the core's provider key or its display name.
    static func label(language: MeetingLanguage, engine: String) -> String {
        switch engine.lowercased() {
        case "parakeet": return "AUTO · Parakeet"
        case "hviske": return "DA · hviske"
        default: return "\(language == .auto ? "AUTO" : language.rawValue.uppercased()) · Whisper"
        }
    }

    /// For VoiceOver: "Read in Danish by hviske", "Language detected automatically, read by Whisper".
    static func spoken(language: MeetingLanguage, engine: String) -> String {
        let name: String
        switch engine.lowercased() {
        case "parakeet": return "Language detected automatically, read by Parakeet"
        case "hviske": return "Read in Danish by hviske"
        default: name = "Whisper"
        }
        switch language {
        case .auto: return "Language detected automatically, read by \(name)"
        case .da: return "Read in Danish by \(name)"
        case .en: return "Read in English by \(name)"
        case .de: return "Read in German by \(name)"
        }
    }

    /// Whether the engine is Parakeet, which takes no language (the menu then shows `MeetingLanguage.parakeetFooter`).
    static func ignoresLanguage(engine: String) -> Bool { engine.lowercased() == "parakeet" }
}

// MARK: - Getting ready

/// What the screen says between pressing Record and the take actually running. Loading the speech model takes several seconds on a
/// phone, and nothing is being recorded until it is ready, so the screen has to say so.
enum RecordingStartCopy {
    /// `engine`: the saved speech engine being made ready ("hviske", "parakeet"), or nil when there is nothing to load.
    /// `title` is the italic line, `detail` the small caption under it.
    static func lines(engine: String?) -> (title: String, detail: String) {
        switch engine {
        case "hviske":
            return ("Loading Danish speech recognition", "Nothing is being recorded yet")
        case "parakeet":
            return ("Loading speech recognition", "Nothing is being recorded yet")
        default:
            return ("Getting ready", "Nothing is being recorded yet")
        }
    }
}

// MARK: - Consent

struct ConsentParticipantState: Equatable, Identifiable {
    var name: String
    var agreed: Bool
    var id: String { name.lowercased() }
}

/// What leaves the phone when a meeting goes to Skjald Cloud: the audio, or (a transcript exists) only its text.
enum CloudSend: Equatable {
    case audio, text
}

/// LEGAL COPY (pending sign-off, as on the web): quoted from the v4 prototype, never edited or translated here.
struct RecordingConsentWording: Equatable {
    let region: String
    let label: String
    let language: String
    let text: String
    /// English line added under `text` when the meeting goes to Skjald Cloud; nil for a device meeting.
    var cloudLine: String?

    /// Everything the card says, as one string: what the consent record keeps.
    var announced: String { [text, cloudLine].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n\n") }

    // PENDING LEGAL SIGN-OFF: `audio` is the draft in docs/COUNSEL_BRIEF_APP_STORE.md section 3, quoted exactly.
    // `text` is that draft with "the audio is uploaded" changed to say only the transcript text goes (the
    // transcript-only path, same section); counsel has not read it. English only until counsel and a native
    // speaker have read Danish, German and French. Verbatim with frontend/src/lib/consentWording.ts.
    private static let cloudLines: [CloudSend: String] = [
        .audio: "I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.",
        .text: "I’m recording this meeting. If I send it to Skjald Cloud, the transcript text (not the audio) is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.",
    ]

    /// Whether the region's own sentence is dropped for a Cloud meeting. It says the recording "stays on my
    /// machine" in every region (Danish, German and French, and the English fallback), which is false for Cloud,
    /// and those texts cannot be rewritten until counsel and a native speaker have read new ones. The CPO ruled on
    /// 2026-11-01: hide it, so the English Cloud line stands alone. Set to false to show both again. (Hiding it in
    /// Germany also drops "Ist das für alle in Ordnung?"; the agree-first gate itself is separate and untouched.)
    /// The card's language becomes English with it, so the consent record matches what was shown. Same switch as
    /// `HIDE_REGION_TEXT_FOR_CLOUD` in frontend/src/lib/consentWording.ts.
    static let hidesRegionTextForCloud = true

    private static let wordings: [String: (label: String, language: String, text: String)] = [
        "DK": ("Danmark", "da", "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine."),
        "DE": ("Deutschland", "de", "Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Rechner. Ist das für alle in Ordnung?"),
        "FR": ("France", "fr", "J’enregistre cette réunion. L’enregistrement et le compte rendu restent sur ma machine."),
    ]
    private static let fallbackText = "I’m recording this meeting. The recording and the notes stay on my machine."

    /// `cloud` is what leaves the phone when this meeting goes to Skjald Cloud; nil (a device meeting) is today's wording.
    static func `for`(region: String, cloud: CloudSend? = nil) -> RecordingConsentWording {
        var wording = regionWording(region)
        if let cloud {
            if hidesRegionTextForCloud { wording = RecordingConsentWording(region: wording.region, label: wording.label, language: "en", text: "") }
            wording.cloudLine = cloudLines[cloud]
        }
        return wording
    }

    private static func regionWording(_ region: String) -> RecordingConsentWording {
        if let known = wordings[region] {
            return RecordingConsentWording(region: region, label: known.label, language: known.language, text: known.text)
        }
        let label = Locale(identifier: "en").localizedString(forRegionCode: region) ?? region
        return RecordingConsentWording(region: region, label: label, language: "en", text: fallbackText)
    }
}

enum RecordingConsentRules {
    private static func key(_ name: String) -> String { name.lowercased() }

    /// "  Mette   Jensen " -> "Mette Jensen".
    static func normaliseName(_ raw: String) -> String {
        raw.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }

    /// Adds someone who has not agreed yet. Blank names and names already on the list (any case) change nothing.
    static func add(_ list: [ConsentParticipantState], _ raw: String) -> [ConsentParticipantState] {
        let name = normaliseName(raw)
        if name.isEmpty || list.contains(where: { key($0.name) == key(name) }) { return list }
        return list + [ConsentParticipantState(name: name, agreed: false)]
    }

    static func remove(_ list: [ConsentParticipantState], _ name: String) -> [ConsentParticipantState] {
        list.filter { key($0.name) != key(name) }
    }

    static func toggle(_ list: [ConsentParticipantState], _ name: String) -> [ConsentParticipantState] {
        list.map { key($0.name) == key(name) ? ConsentParticipantState(name: $0.name, agreed: !$0.agreed) : $0 }
    }

    /// Calendar attendees become the list, unless someone has been added by hand already.
    static func seed(_ list: [ConsentParticipantState], _ names: [String]) -> [ConsentParticipantState] {
        if !list.isEmpty { return list }
        return names.reduce(list) { add($0, $1) }
    }

    struct Confirm: Equatable {
        let label: String
        /// Record does nothing until this is true.
        let enabled: Bool
    }

    /// The Record button. In the announce-only flow it confirms the act, not just the action:
    /// "Record". Where everyone must agree (`strict`) it waits on the people ticked off
    /// ("2 of 4 agreed"), and on someone being there at all, and then just says Record.
    static func confirm(strict: Bool, participants: [ConsentParticipantState]) -> Confirm {
        if !strict { return Confirm(label: "Record", enabled: true) }
        if participants.isEmpty { return Confirm(label: "Add who is in the room", enabled: false) }
        let agreed = participants.filter(\.agreed).count
        if agreed < participants.count { return Confirm(label: "\(agreed) of \(participants.count) agreed", enabled: false) }
        return Confirm(label: "Record", enabled: true)
    }

    /// Whether the announcement screen comes up at all: Settings > "Announce before recording",
    /// except where everyone must agree.
    static func announcementRequired(announce: Bool, strict: Bool) -> Bool { announce || strict }

    private static let holdWarningText =
        "This recording was already running before it could be held, so what it has captured so far is being saved."

    /// A line to add under the rule when the take is not really held; nil when nothing needs saying.
    static func holdWarning(strict: Bool, held: Bool) -> String? { strict && !held ? holdWarningText : nil }

    // MARK: Cancel

    private static let cancelDeletesNothing = "Cancel deletes nothing. No audio is kept until you press Record."

    private static func wholeSeconds(_ seconds: Double) -> Int { max(0, Int(seconds.rounded(.down))) }

    /// "12 seconds", "1 second"; before the first full second, "audio".
    private static func recordedSoFar(_ seconds: Double) -> String {
        let n = wholeSeconds(seconds)
        if n == 0 { return "audio" }
        return "\(n) \(n == 1 ? "second" : "seconds")"
    }

    /// The line under Cancel. While the take is held in memory (everyone must agree, and nothing has
    /// reached the disk yet) Cancel loses nothing. Otherwise the take has been live and checkpointed
    /// since the start, so the line counts what goes: "Cancel deletes the 12 seconds recorded so far."
    static func cancelLine(held: Bool, seconds: Double) -> String {
        if held { return cancelDeletesNothing }
        return "Cancel deletes the \(recordedSoFar(seconds)) recorded so far."
    }

    /// Cancel asks first only when there is something on disk to lose.
    static func cancelNeedsConfirmation(held: Bool) -> Bool { !held }

    struct CancelConfirmation: Equatable {
        let title: String
        let message: String
        /// The destructive button.
        let delete: String
        /// The way back to the announcement.
        let keep: String
    }

    /// What the confirmation asks when Cancel would delete audio.
    static func cancelConfirmation(seconds: Double) -> CancelConfirmation {
        CancelConfirmation(
            title: "Delete the recording so far?",
            message: cancelLine(held: false, seconds: seconds),
            delete: "Delete",
            keep: "Keep recording"
        )
    }

    // MARK: Region

    /// The regions the chip offers: Denmark, Germany, France.
    static let regions = ["DK", "DE", "FR"]

    /// The picker's rows: the three regions, plus the current one when the core knows a region the
    /// chip does not offer (it then still has a row to be marked on).
    static func regionOptions(current: String) -> [String] {
        regions.contains(current) ? regions : regions + [current]
    }

    // PENDING LEGAL SIGN-OFF, like the announcements: the prototype's one-line rules, quoted exactly.
    private static let rules = [
        "DK": "In Denmark you may record a conversation you take part in. Saying so is courtesy, not law.",
        "DE": "In Germany everyone has to agree first. Tap each person as they say yes.",
        "FR": "In France people must be told and able to object. Skjald keeps the record that you told them.",
    ]

    /// The one-line rule under the announcement.
    static func ruleLine(region: String, strict: Bool) -> String {
        rules[region] ?? (strict
            ? "Everyone has to agree first. Tap each person as they say yes."
            : "Tell people you are recording. Skjald keeps the record that you told them.")
    }
}

// MARK: - Interruptions (a call, the battery)

enum InterruptionCause: Equatable { case call, battery }

struct InterruptionNotice: Equatable {
    let text: String
    /// The button beside it: resume the recording, or keep it going.
    let primary: String
}

enum InterruptionCopy {
    static func notice(cause: InterruptionCause, mac: Bool, deviceName: String, batteryLevel: Double?, clock: String) -> InterruptionNotice {
        if cause == .battery {
            let percent = Int(((batteryLevel ?? 0) * 100).rounded())
            return InterruptionNotice(
                text: "The \(deviceName) is at \(percent)%. Recording continues. Plug in if you can.",
                primary: "Keep recording"
            )
        }
        return InterruptionNotice(
            text: "\(mac ? "Another app took the microphone" : "A call came in"). Recording paused itself at \(clock). Nothing was lost.",
            primary: "Resume"
        )
    }

    /// A call outranks the battery warning: the recording is paused, so that is the one to answer.
    static func active(interruptedAt: Double?, lowBattery: Double?) -> InterruptionCause? {
        if interruptedAt != nil { return .call }
        return lowBattery != nil ? .battery : nil
    }
}

// MARK: - Recovery states while recording

enum RecordingNoticeKind: Hashable { case audio, storage, noisy, long, transcription, fallingBehind, deviceLoad }

/// How hard the phone is working, from `ProcessInfo.thermalState` and Low Power Mode. Pure so the rules can be tested; the
/// app reads the two values in `DeviceLoadReader` (RuntimeSafeguards.swift).
struct DeviceLoad: Equatable {
    /// `ProcessInfo.ThermalState` as 0 nominal, 1 fair, 2 serious, 3 critical.
    let thermal: Int
    let lowPower: Bool

    static let normal = DeviceLoad(thermal: 0, lowPower: false)

    /// Serious or critical heat, or Low Power Mode: do less work.
    var reduced: Bool { thermal >= 2 || lowPower }
    var hot: Bool { thermal >= 2 }
}

/// Why the audio is no longer being kept, while the take is still open on screen.
enum AudioProblem: Equatable {
    /// The phone's storage is full: the file ends where it ran out.
    case diskFull
    /// The audio file could not be written for another reason.
    case writeFailed
    /// No sound has come in from the microphone (a headset connected or dropped, or the capture stopped).
    case micStopped

    /// The core's `recording-write-failed` reason: "disk_full", or anything else (a write error).
    static func fromWriteFailure(_ reason: String?) -> AudioProblem {
        reason == "disk_full" ? .diskFull : .writeFailed
    }

    /// The clock and the transcript stop with the audio that is kept. A silent microphone may come back, so it does not freeze.
    var endsTheTake: Bool { self != .micStopped }
}

struct RecordingNotice: Equatable {
    let kind: RecordingNoticeKind
    let tag: String
    let title: String
    let body: String
    /// The filled button.
    let primary: String
    /// The glass button; nil when the state has nothing to offer there.
    let secondary: String?
}

enum RecordingNotices {
    private static let MB = 1024.0 * 1024.0
    private static let GB = 1024.0 * MB

    /// Below this much free space the notice shows.
    static let storageLowBytes = 500 * MB
    /// How much a minute of recording takes, rounded up: 16 kHz mono 16-bit is 1.83 MiB a minute (about 1.9 MB).
    static let bytesPerMinute = 2 * MB
    private static let storageTargetBytes = 2 * GB
    /// "Two hours in".
    static let longRecordingSeconds = 2.0 * 3600
    /// Lines at or under this confidence count as hard to hear.
    static let lowConfidence: Float = 0.5
    /// This many of the last `noisyWindow` spoken lines have to be low.
    static let noisyWindow = 4
    static let noisyLowLines = 3

    /// This many transcription errors in a row, with no line read in between, and the notice shows.
    static let transcriptionFailureLimit = 3

    static func transcriptionStalled(_ failuresInARow: Int) -> Bool { failuresInARow >= transcriptionFailureLimit }

    static func transcriptionStalledNotice() -> RecordingNotice {
        RecordingNotice(
            kind: .transcription,
            tag: "Not transcribing",
            title: "The transcript has stopped",
            body: "The speech model is failing. The audio is still being recorded; when you stop, use \u{201C}Transcribe the rest\u{201D} on this meeting. If it keeps happening, choose a smaller speech model in Settings.",
            primary: "Got it",
            secondary: nil
        )
    }

    /// The core's `transcription-falling-behind`: the speech engine is reading slower than people talk and the
    /// speech waiting would take more than 30 seconds to clear. The audio is safe; the live text trails.
    static func fallingBehindNotice() -> RecordingNotice {
        RecordingNotice(
            kind: .fallingBehind,
            tag: "Running behind",
            title: "The live text is catching up",
            body: "The speech model is reading slower than people are talking. The audio is still being recorded. If the text cannot catch up, use \u{201C}Transcribe the rest\u{201D} on this meeting when you stop.",
            primary: "Got it",
            secondary: nil
        )
    }

    /// The audio has stopped being kept, or stopped arriving. `device` is "phone" or "iPad".
    static func audioNotice(_ problem: AudioProblem, device: String) -> RecordingNotice {
        switch problem {
        case .diskFull:
            return RecordingNotice(
                kind: .audio,
                tag: "Storage full",
                title: "Recording has stopped",
                body: "The \(device) is full, so no more audio can be saved. Everything up to this point is kept. Stop to save it, then free up space before the next meeting.",
                primary: "Stop and save",
                secondary: nil
            )
        case .writeFailed:
            return RecordingNotice(
                kind: .audio,
                tag: "Not saving",
                title: "Recording has stopped",
                body: "The audio could not be saved on the \(device). Everything up to this point is kept. Stop to save it.",
                primary: "Stop and save",
                secondary: nil
            )
        case .micStopped:
            return RecordingNotice(
                kind: .audio,
                tag: "No sound",
                title: "The microphone stopped",
                body: "No audio is coming in. This can happen when a headset connects or drops. Everything up to this point is kept. Skjald keeps trying, or stop to save it now.",
                primary: "Stop and save",
                secondary: "Keep waiting"
            )
        }
    }

    /// Hot or in Low Power Mode. The take carries on; the phone is working less and the write-up waits.
    static func deviceLoadNotice(_ load: DeviceLoad, device: String) -> RecordingNotice {
        RecordingNotice(
            kind: .deviceLoad,
            tag: load.hot ? "Running hot" : "Low Power Mode",
            title: load.hot ? "The \(device) is hot" : "Working a little slower",
            body: load.hot
                ? "Skjald is doing less so the \(device) can cool down. The audio is still being recorded, and the write-up waits until it has cooled."
                : "Low Power Mode makes the \(device) slower. The audio is still being recorded, and the write-up waits until you turn it off.",
            primary: "Got it",
            secondary: nil
        )
    }

    static func storageLow(_ freeBytes: UInt64?) -> Bool {
        guard let freeBytes else { return false }
        return Double(freeBytes) < storageLowBytes
    }

    /// "1.5", "2": one decimal, without a trailing ".0".
    private static func gigabytes(_ bytes: Double) -> String {
        let rounded = (bytes / GB * 10).rounded() / 10
        return rounded == rounded.rounded() ? String(Int(rounded)) : String(rounded)
    }

    /// `device` is the word the app uses for this device ("phone", "iPad").
    static func storage(freeBytes: UInt64, device: String) -> RecordingNotice {
        let minutes = max(1, Int((Double(freeBytes) / bytesPerMinute).rounded(.down)))
        let toFree = max(storageTargetBytes - Double(freeBytes), GB / 2)
        return RecordingNotice(
            kind: .storage,
            tag: "Storage almost full",
            title: "About \(minutes) minutes left",
            body: "Recording stops when the \(device) is full. Free up \(gigabytes(toFree)) GB, or move older audio off the \(device).",
            primary: "Manage storage",
            secondary: "Keep recording"
        )
    }

    /// Whether the last spoken lines were mostly ones the engine was unsure of.
    static func hardToHear(_ confidences: [Float?]) -> Bool {
        let known = Array(confidences.compactMap { $0 }.suffix(noisyWindow))
        if known.count < noisyWindow { return false }
        return known.filter { $0 < lowConfidence }.count >= noisyLowLines
    }

    static func noisy(device: String) -> RecordingNotice {
        RecordingNotice(
            kind: .noisy,
            tag: "Hard to hear",
            title: "The room is loud",
            body: "Move the \(device) closer to whoever is speaking. A larger model helps with hard audio.",
            primary: "Got it",
            // "Turn on larger model" needs Skjald Cloud's larger model, which does not exist yet.
            secondary: nil
        )
    }

    /// `batteryLevel` (0..1) is known only when the device reported it.
    static func long(batteryLevel: Double?, device: String) -> RecordingNotice {
        let battery = batteryLevel.map { "Battery is at \(Int(($0 * 100).rounded()))%. " } ?? ""
        return RecordingNotice(
            kind: .long,
            tag: "Two hours in",
            title: "Still recording",
            body: "\(battery)Long recordings are saved in chunks, so nothing is lost if the \(device) dies.",
            primary: "Keep recording",
            secondary: "Stop and save"
        )
    }

    static func longRecording(_ seconds: Double) -> Bool { seconds >= longRecordingSeconds }

    /// One at a time, most urgent first; once answered a state stays away for this recording.
    static func current(
        recording: Bool,
        seconds: Double,
        freeBytes: UInt64?,
        confidences: [Float?],
        device: String,
        batteryLevel: Double?,
        dismissed: Set<RecordingNoticeKind>,
        transcriptionFailures: Int = 0,
        fallingBehind: Bool = false,
        audioProblem: AudioProblem? = nil,
        deviceLoad: DeviceLoad = .normal
    ) -> RecordingNotice? {
        guard recording else { return nil }
        if let audioProblem, audioProblem.endsTheTake || !dismissed.contains(.audio) { return audioNotice(audioProblem, device: device) }
        if transcriptionStalled(transcriptionFailures), !dismissed.contains(.transcription) { return transcriptionStalledNotice() }
        if fallingBehind, !dismissed.contains(.fallingBehind) { return fallingBehindNotice() }
        if deviceLoad.reduced, !dismissed.contains(.deviceLoad) { return deviceLoadNotice(deviceLoad, device: device) }
        if storageLow(freeBytes), !dismissed.contains(.storage), let freeBytes { return storage(freeBytes: freeBytes, device: device) }
        if longRecording(seconds), !dismissed.contains(.long) { return long(batteryLevel: batteryLevel, device: device) }
        if hardToHear(confidences), !dismissed.contains(.noisy) { return noisy(device: device) }
        return nil
    }
}

// MARK: - Processing / Unfinished wording (frontend/src/lib/processing.ts)

enum ProcessingRules {
    /// The one italic line under the reels, in the order it is shown.
    static let writeUpLines = ["Listening back…", "Writing it up…", "Almost. Reading it once more."]

    private static let almostShare = 0.8

    /// Which line to show. Still transcribing the last of the audio: listening back. Then writing;
    /// and once the device's own estimate is nearly used up, "Almost".
    static func writeUpLineIndex(transcribing: Bool, elapsedSeconds: Double, estimateSeconds: Double) -> Int {
        if transcribing { return 0 }
        if estimateSeconds > 0 && elapsedSeconds >= estimateSeconds * almostShare { return 2 }
        return 1
    }

    /// The line while a recording is being stopped and saved: "Listening back" while the last of the
    /// audio is still being transcribed, "Writing it up" once that is done and the recording is saved.
    static func stopLineIndex(saving: Bool) -> Int { saving ? 1 : 0 }

    /// The caption under the line: how long the meeting was, and where it is being written.
    static func caption(clock: String, device: String, place: WritePlace = .device) -> String {
        place.captionPlace(device: device).map { "\(clock) · \($0)" } ?? clock
    }

    /// Shown when the outcome could not be written.
    static func outcomeFailedNote(_ error: String?) -> String {
        "The outcome could not be written\(FailureText.after(error)). The recording and the transcript are kept."
    }

    /// A take recorded while the speech model is still downloading has no transcript to write from. That is not a
    /// failure of the outcome: the recording is safe and waits for the model.
    static func waitsForSpeechModel(error: String?, modelPresent: Bool) -> Bool {
        !modelPresent && FailureText.kind(error) == .model
    }

    static let waitingForModelTitle = "Waiting for the speech model."

    static func waitingForModelNote(device: String) -> String {
        "Your recording is safe on this \(device). It is written up once the speech model has finished downloading; you can leave the app."
    }

    private static func wholeMinutes(_ seconds: Double?) -> Int? {
        guard let seconds else { return nil }
        let m = Int((seconds / 60).rounded(.down))
        return m >= 1 ? m : nil
    }

    /// "The write-up stopped 31 minutes in. Your recording is whole."
    static func unfinishedTitle(transcribedUntil: Double?) -> String {
        let stopped = wholeMinutes(transcribedUntil).map { "\($0) \($0 == 1 ? "minute" : "minutes") in" } ?? "early"
        return "The write-up stopped \(stopped). Your recording is whole."
    }

    /// Why it stopped, in the prototype's voice. The core's reason is free text (often an engine
    /// error), so it is matched for the causes a person can do something about, never shown raw.
    static func unfinishedBody(reason: String?, device: String) -> String {
        let text = (reason ?? "").lowercased()
        if text.range(of: #"memory|\boom\b|alloc"#, options: .regularExpression) != nil {
            return "The \(device) ran low on memory. Try again when it is idle, or read what you have."
        }
        if text.range(of: #"sleep|suspend|background"#, options: .regularExpression) != nil {
            return "The \(device) went to sleep before it finished. Try again while it stays awake, or read what you have."
        }
        return "The transcriber stopped before the end. Try again, or read what you have."
    }

    /// "Read 31 min": the button that opens what there is. Under a minute it just says so.
    static func readPartialLabel(transcribedUntil: Double?) -> String {
        wholeMinutes(transcribedUntil).map { "Read \($0) min" } ?? "Read what I have"
    }
}

// MARK: - A failure said plainly

/// The line a person reads when something failed. The core's own message is engine text ("Unable to create
/// the llama context", "Could not reach Skjald Cloud"): it belongs in Settings > Diagnostics, where the caller
/// that has it adds a line, and never on screen. Matched for the causes a person can do something about, like
/// `ProcessingRules.unfinishedBody`; anything else is one plain line.
enum FailureText {
    enum Kind { case memory, network, model, disk, other }

    /// Which cause the core's text names. Order matters: a write-up that ran out of memory also names the model.
    static func kind(_ raw: String?) -> Kind {
        let text = (raw ?? "").lowercased()
        if text.isEmpty { return .other }
        if text.range(of: #"memory|llama context|\boom\b|alloc|jetsam"#, options: .regularExpression) != nil { return .memory }
        if text.range(of: #"could not reach|network|offline|timeout|timed out|connection|connect|internet|socket|url"#, options: .regularExpression) != nil { return .network }
        if text.range(of: #"no space|disk|storage|enospc"#, options: .regularExpression) != nil { return .disk }
        if text.range(of: #"model|whisper|parakeet|hviske|no transcript"#, options: .regularExpression) != nil { return .model }
        return .other
    }

    /// A clause a sentence can carry after a colon: "I could not write this up: the phone ran out of memory."
    static func clause(_ raw: String?) -> String {
        switch kind(raw) {
        case .memory: return "the phone ran out of memory"
        case .network: return "the connection failed"
        case .model: return "the speech model is not ready"
        case .disk: return "the phone has no space left"
        case .other: return "something went wrong"
        }
    }

    /// ": the phone ran out of memory", or "" when there is no message to add anything the sentence does not already say.
    static func after(_ raw: String?) -> String {
        guard let raw, !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return "" }
        return ": \(clause(raw))"
    }
}

// MARK: - Audio session activation

/// What to do when `AVAudioSession.setActive(true)` fails with "Session activation failed". Two codes
/// come back for causes that look the same to the caller:
/// - `insufficientPriority` ('!pri', 561017449): another app with priority controls the audio. In
///   practice a call (phone, FaceTime, a VoIP app), which a recording session may not take over.
/// - `cannotInterruptOthers` ('!int', 560557684): a non-mixable session tried to go active while the
///   app was not in the foreground, which happens when a Shortcut, the Action button or a reminder's
///   Record starts a take while iOS is still bringing the app forward; or a call again.
/// A call is told in words. The foreground case clears itself within a moment, so activation is
/// tried again briefly before giving up.
enum AudioSessionActivation {
    /// `AVAudioSession.ErrorCode.insufficientPriority`.
    static let insufficientPriority = 0x2170_7269
    /// `AVAudioSession.ErrorCode.cannotInterruptOthers`.
    static let cannotInterruptOthers = 0x2169_6E74
    static let retryDelay: TimeInterval = 0.25
    /// While the app is still coming to the foreground: 2 s in all.
    static let backgroundRetries = 8
    /// In the foreground the state can lag a system prompt (the microphone permission) by a frame or two.
    static let foregroundRetries = 2

    enum Decision: Equatable {
        /// Wait `retryDelay` and try again.
        case retry
        /// A call has the microphone.
        case inCall
        /// Nothing explains it but a call the system did not report, or another app holding the microphone.
        case microphoneBusy
        /// The app never made it to the foreground.
        case notOnScreen
        /// Not one of these errors: pass it on.
        case other
    }

    static func decide(code: Int, inCall: Bool, foreground: Bool, attempt: Int) -> Decision {
        switch code {
        case insufficientPriority:
            if inCall { return .inCall }
            return attempt < foregroundRetries ? .retry : .microphoneBusy
        case cannotInterruptOthers:
            if inCall { return .inCall }
            if attempt < (foreground ? foregroundRetries : backgroundRetries) { return .retry }
            return foreground ? .microphoneBusy : .notOnScreen
        default:
            return .other
        }
    }

    /// The sentence shown under "Couldn't start recording".
    static func message(_ decision: Decision, device: String) -> String? {
        switch decision {
        case .inCall:
            return "A call is in progress on this \(device). Skjald can't record while the call has the microphone. End the call, then try again."
        case .microphoneBusy:
            return "A call or another app is using the microphone. End it, then try again."
        case .notOnScreen:
            return "Skjald has to be on screen to start recording. Open it, then tap Record."
        case .retry, .other:
            return nil
        }
    }
}

// MARK: - The microphone (room capture)

/// The iPhone records a room, not a call: the audio session runs in measurement mode and the input is
/// the room's microphone, meaning built in, USB or Bluetooth, and never the receiver. These are the
/// parts of that choice that can be checked without a device. The port types are `AVAudioSession.Port`
/// raw values, mapped here so this file still compiles on its own (scripts/test-recording-rules.sh).
enum CaptureInputRules {
    /// What an input is, in one word: the menu's second line.
    enum Kind: String, Equatable {
        case builtIn
        case usb
        case bluetooth
        case wired
        case other

        var label: String {
            switch self {
            case .builtIn: return "Built-in"
            case .usb: return "USB"
            case .bluetooth: return "Bluetooth"
            case .wired: return "Wired"
            case .other: return "Input"
            }
        }
    }

    /// The session a room take runs in, as `AVAudioSession`'s own raw values, so the screen's code
    /// reads it from here instead of hard-coding a second copy. `playAndRecord` keeps a call or a
    /// notification from fighting the session and lets Bluetooth be the input; `measurement` keeps
    /// the call voice processing out of the room; the speaker stays the output, not the earpiece.
    struct Session: Equatable {
        let category: String
        let mode: String
    }

    static let room = Session(category: "playAndRecord", mode: "measurement")

    static func kind(portType: String) -> Kind {
        switch portType {
        case "BuiltInMic": return .builtIn
        case "USBAudio": return .usb
        case "BluetoothHFP", "BluetoothLE": return .bluetooth
        case "HeadsetMic", "LineIn", "AVB": return .wired
        default: return .other
        }
    }

    /// A microphone that can hear a room. The receiver (the call earpiece) cannot: a take that picked
    /// it up would sound like a phone held to the ear, so it is never preferred.
    static func isRoomInput(portType: String) -> Bool {
        switch kind(portType: portType) {
        case .builtIn, .usb, .bluetooth, .wired: return true
        case .other: return false
        }
    }

    /// Which input a room take should prefer: the current one when it can hear a room, else the first
    /// offered input that can. nil means the session's route already suits a room, so it is left alone.
    static func preferredIndex(current: String?, available: [String]) -> Int? {
        if let current, isRoomInput(portType: current) { return nil }
        return available.firstIndex(where: { isRoomInput(portType: $0) })
    }

    /// The level meter's fill for a buffer's peak, 0 to 1: -60 dBFS at the foot and 0 dBFS at the top,
    /// so a quiet room sits near the foot and a clipped one reaches it. A linear bar would barely move,
    /// because speech lives in the top 40 dB.
    static func meterFill(peak: Float) -> Double {
        let p = Double(max(0, min(1, peak)))
        guard p > 0 else { return 0 }
        let db = 20 * log10(p)
        return min(1, max(0, (db + 60) / 60))
    }
}
