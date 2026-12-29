import Foundation
import UIKit

// The wording and the small calculations behind Settings, ported literally from
// frontend/src/components/settings/{model,retention,privacy,destinations,languages,vocabulary,plan}.ts and
// frontend/src/lib/{notificationPermission,summary-languages}.ts. Pure, so they are testable without a view.

enum SettingsCopy {
    // MARK: Helpers
    static func plural(_ n: Int, _ one: String, _ many: String) -> String { "\(n) \(n == 1 ? one : many)" }
    static func plural(_ n: UInt64, _ one: String, _ many: String) -> String { plural(Int(n), one, many) }

    private static func formatter(_ format: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = format
        return f
    }

    static func parseDate(_ iso: String) -> Date? {
        let plain = ISO8601DateFormatter()
        if let d = plain.date(from: iso) { return d }
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: iso)
    }

    /// "12 August": the day a scheduled deletion happens, or a hold began.
    static func dayLabel(_ iso: String) -> String {
        parseDate(iso).map { formatter("d MMMM").string(from: $0) } ?? iso
    }

    /// "12 Aug · 14:02".
    static func receiptWhen(_ iso: String) -> String {
        parseDate(iso).map { formatter("d MMM · HH:mm").string(from: $0) } ?? iso
    }

    /// "14:02", or "12 Aug 14:02" when the event is on another day than the trail's first.
    static func auditTime(_ at: String, first: String) -> String {
        guard let when = parseDate(at), let firstDate = parseDate(first) else { return at }
        let day = formatter("yyyy-MM-dd")
        let sameDay = day.string(from: when) == day.string(from: firstDate)
        return formatter(sameDay ? "HH:mm" : "d MMM HH:mm").string(from: when)
    }

    /// "12 Aug · 14:02", under a session's title in the picker.
    static func sessionOptionNote(_ iso: String) -> String { receiptWhen(iso) }

    /// "12 August 2026", in the hold picker.
    static func longDay(_ iso: String) -> String {
        parseDate(iso).map { formatter("d MMMM yyyy").string(from: $0) } ?? iso
    }

    // MARK: Device
    /// "phone", "iPad": the word the copy uses ("all on this phone").
    static var deviceWord: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "phone" }
    /// "iPhone" or "iPad": "Free · on this iPad".
    static var deviceName: String { UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone" }

    // MARK: Settings list (model.ts)
    /// The mono headings of the grouped list.
    static let sectionAccount = "Account"
    static let sectionProcessing = "Processing"
    static let sectionMeetings = "Meetings"
    static let sectionPrivacy = "Privacy & data"
    static let sectionApp = "App"
    static let sectionDevices = "Devices"

    /// "Notion, Mail", "Notion, Mail +1", or "None": the destinations that are switched on.
    static func destinationsValue(_ list: [SettingsDestination]) -> String {
        let on = list.filter { $0.enabled }.map { $0.name }
        if on.isEmpty { return "None" }
        return on.count <= 2 ? on.joined(separator: ", ") : "\(on.prefix(2).joined(separator: ", ")) +\(on.count - 2)"
    }

    /// "Google", "Google, Outlook", or "Off": the calendars that are connected.
    static func calendarValue(_ connected: [String]) -> String {
        connected.isEmpty ? "Off" : connected.joined(separator: ", ")
    }

    /// "90 days", or "Keep": how long the recordings stay.
    static func privacyValue(_ audio: String) -> String {
        switch audio {
        case "7d": return "7 days"
        case "30d": return "30 days"
        case "90d": return "90 days"
        default: return "Keep"
        }
    }

    /// "Auto" while the outcome follows the meeting's language, else the language's name.
    static func languageValue(_ pinned: String?) -> String {
        guard let pinned else { return "Auto" }
        return labelForCode(pinned)
    }

    /// "Dark", "Light" or "System".
    static func themeValue(_ preference: String) -> String { preference.prefix(1).uppercased() + preference.dropFirst() }

    // MARK: Retention (retention.ts)
    static let retentionOptions: [(value: String, label: String)] = [
        ("7d", "7 days"), ("30d", "30 days"), ("90d", "90 days"), ("keep", "Keep"),
    ]

    static func periodLabel(_ period: String) -> String {
        retentionOptions.first { $0.value == period }?.label ?? period
    }

    /// The line under the control when transcripts are also set to be deleted (an older build could do that).
    static func textScheduleNotice(_ text: String) -> String {
        text == "keep" ? "" : "Transcripts are also set to be deleted after \(periodLabel(text).lowercased())."
    }

    /// The "Next" line.
    static func nextLine(audio: String, text: String, nextCount: UInt64, nextDate: String?) -> String {
        if audio == "keep" && text == "keep" { return "Nothing is scheduled. Everything stays until you delete it." }
        let transcripts = text == "keep" ? "transcripts are kept." : "transcripts after \(periodLabel(text).lowercased())."
        let recordings: String
        if audio == "keep" {
            recordings = "Recordings are kept"
        } else if nextCount > 0, let nextDate {
            recordings = "\(plural(nextCount, "recording", "recordings")) \(nextCount == 1 ? "goes" : "go") on \(dayLabel(nextDate))"
        } else {
            recordings = "No recording is due yet"
        }
        return "\(recordings); \(transcripts) Sessions on hold are skipped."
    }

    static func hasImpact(_ i: RetentionImpact) -> Bool { i.sessions > 0 || i.recordings > 0 }

    /// "Delete 12 sessions and 3 recordings now?"
    static func impactHeading(_ i: RetentionImpact) -> String {
        var parts: [String] = []
        if i.sessions > 0 { parts.append(plural(i.sessions, "session", "sessions")) }
        if i.recordings > 0 { parts.append(plural(i.recordings, "recording", "recordings")) }
        return "Delete \(parts.joined(separator: " and ")) now?"
    }

    static let impactBody =
        "This happens now and cannot be undone. Sessions on hold are skipped. Anything already sent stays where it went."
    static let freeUpHeading = "Delete every recording?"
    static let freeUpBody = "Transcripts, outcomes and notes stay. Sessions on hold keep their recording."

    /// "1.4 GB" or "312 MB" (at least 1 MB).
    static func formatBytes(_ bytes: UInt64) -> String {
        let gb = Double(1 << 30)
        if Double(bytes) >= gb { return String(format: "%.1f GB", Double(bytes) / gb) }
        return "\(max(1, Int((Double(bytes) / Double(1 << 20)).rounded()))) MB"
    }

    /// "12 sessions · 1.4 GB"
    static func storageLine(_ s: SettingsStorage) -> String {
        "\(plural(s.sessions, "session", "sessions")) · \(formatBytes(s.bytes))"
    }

    /// "Held since 28 July" or "Follows the schedule".
    static func holdDescription(_ hold: SettingsHoldRow) -> String {
        if let held = hold.heldAt { return "Held since \(dayLabel(held))" }
        return "Follows the schedule"
    }

    // MARK: Privacy status (privacy.ts)
    private static let providerLabels: [String: String] = [
        "openai": "OpenAI", "claude": "Claude", "groq": "Groq", "ollama": "Ollama", "openrouter": "OpenRouter",
        "custom-openai": "a custom endpoint",
    ]
    private static let builtInProviders = ["builtin-ai", "local-llama", "localllama"]

    static func providerLabel(_ provider: String) -> String { providerLabels[provider.lowercased()] ?? provider }

    static func sentenceCase(_ text: String) -> String { text.prefix(1).uppercased() + text.dropFirst() }

    /// Who besides this device gets what, as one sentence; nil when nothing leaves on its own.
    static func whatLeaves(_ record: ProcessingRecord) -> String? {
        let t = record.transcription, o = record.outcome
        if record.processOn == "cloud" {
            return "The audio goes to Skjald Cloud to be processed. The transcript and outcome come back as text."
        }
        if !t.onDevice { return "The audio goes to \(sentenceCase(t.engine)) to be transcribed." }
        if !o.onDevice || o.sendsTranscriptOffDevice {
            return "The transcript text goes to \(providerLabel(o.provider)) to write outcomes. The audio stays here."
        }
        return nil
    }

    /// The status card's line, and whether data goes anywhere on its own (pink instead of cyan).
    static func privacyStatusLine(sessions: UInt64, audioBytes: UInt64, record: ProcessingRecord?) -> (text: String, leaves: Bool) {
        let held = sessions == 0
            ? "Nothing is recorded yet."
            : "\(plural(sessions, "meeting", "meetings")), \(audioBytes > 0 ? "\(formatBytes(audioBytes)) of audio" : "no audio kept"), all on this \(deviceWord)."
        let leaves = record.flatMap(whatLeaves)
        let tail = record == nil ? "" : (leaves ?? "Nothing leaves it unless you send it.")
        return ([held, tail].filter { !$0.isEmpty }.joined(separator: " "), leaves != nil)
    }

    /// The line at the foot of Settings; nil until the record has been read (no promise before it is known).
    static func settingsPromiseLine(_ record: ProcessingRecord?) -> String? {
        guard let record else { return nil }
        if let leaves = whatLeaves(record) { return leaves }
        return "Audio never leaves the \(deviceWord)."
    }

    // MARK: Delete everything
    static let deleteEverythingPhrase = "delete everything"
    static func phraseMatches(_ typed: String) -> Bool {
        typed.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == deleteEverythingPhrase
    }
    static func deleteEverythingBody() -> String {
        "Every meeting, recording, transcript, outcome, saved word, dictation and voice on this \(deviceWord) is deleted. Meetings on legal hold are kept. Settings, destinations and the receipts of removal requests stay. Anything already sent stays where it went. This cannot be undone."
    }

    static func wipeSummary(_ r: WipeReport) -> String {
        var parts = [
            r.sessionsDeleted == 0
                ? "There were no meetings to delete."
                : "\(plural(r.sessionsDeleted, "meeting", "meetings")) deleted with their recordings.",
        ]
        let other = r.vocabularyDeleted + r.dictationsDeleted + r.voicesDeleted
        if other > 0 { parts.append("\(plural(other, "other record", "other records")) deleted: saved words, dictations and voices.") }
        if r.sessionsHeld > 0 {
            parts.append("\(plural(r.sessionsHeld, "meeting", "meetings")) on legal hold \(r.sessionsHeld == 1 ? "was" : "were") kept.")
        }
        if r.foldersLeft > 0 {
            parts.append("\(plural(r.foldersLeft, "folder", "folders")) could not be emptied and \(r.foldersLeft == 1 ? "is" : "are") still on disk.")
        }
        if r.foldersNotFound > 0 {
            parts.append("\(plural(r.foldersNotFound, "meeting's folder", "meetings' folders")) could not be found on disk, so nothing was removed for \(r.foldersNotFound == 1 ? "it" : "them").")
        }
        if r.orphanFoldersRemoved > 0 {
            parts.append("\(plural(r.orphanFoldersRemoved, "leftover folder", "leftover folders")) that no meeting pointed at \(r.orphanFoldersRemoved == 1 ? "was" : "were") removed.")
        }
        return parts.joined(separator: " ")
    }

    static func progressLine(done: Int, total: Int) -> String { "\(done) of \(total)" }
    static func progressFraction(done: Int, total: Int) -> Double { total > 0 ? Double(done) / Double(total) : 0 }

    // MARK: Voices
    enum Voices {
        static let title = "Voices"
        static let rememberTitle = "Remember voices"
        static func rememberOn() -> String {
            "Name a voice once and Skjald recognises it in later meetings. The voice print stays on this \(deviceWord)."
        }
        static let rememberOff = "New voices are not remembered. Each meeting names its speakers from scratch."
        static let forgetTitle = "Forget all voice prints"
        static let forgetDescription = "Names and what was said stay. Skjald stops recognising anyone until you name them again."
        static let forgetAction = "Forget"
        static let forgetConfirmTitle = "Forget all voice prints?"
        static let forgetConfirmBody =
            "Skjald will no longer recognise anyone it has learned. Names on past meetings and every line stay as they are."
        static let forgetConfirmLabel = "Forget"
        static func done(_ n: UInt64) -> String {
            n == 0 ? "There were no voice prints." : n == 1 ? "Forgot 1 voice print." : "Forgot \(n) voice prints."
        }
    }

    // MARK: Erasure
    static let replacementSpeaker = "a neutral speaker"
    static let eraseMinLength = 2
    static let eraseHint = "Type a name to see where it appears."
    static let eraseTooShort = "Type at least two characters of the name."
    static let eraseNoMatch = "No one by that name appears."
    static let eraseApplyNote =
        "A receipt of the request is kept, without the name, so you can show what was done and when."

    static func searchResultLine(_ s: ErasureSearch) -> String {
        let sessions = s.matches.count
        if sessions == 0 && s.voicePrints == 0 && s.otherMentions == 0 { return eraseNoMatch }
        var parts = [
            s.query,
            sessions == 0 ? "no meetings" : plural(sessions, "meeting", "meetings"),
            plural(s.totalLines, "line", "lines"),
            plural(s.voicePrints, "voice print", "voice prints"),
        ]
        if s.otherMentions > 0 { parts.append(plural(s.otherMentions, "other record", "other records")) }
        return parts.joined(separator: " · ")
    }

    struct ErasureCounts {
        var matched = 0, sessions = 0, lines = 0, held = 0, voicePrints = 0, otherRecords = 0
    }

    static func erasureCounts(_ search: ErasureSearch?) -> ErasureCounts {
        let matches = search?.matches ?? []
        let open = matches.filter { !$0.held }
        return ErasureCounts(
            matched: matches.count, sessions: open.count,
            lines: open.reduce(0) { $0 + Int($1.lineCount) },
            held: matches.count - open.count,
            voicePrints: Int(search?.voicePrints ?? 0),
            otherRecords: Int(search?.otherMentions ?? 0)
        )
    }

    static func erasureModes(matched: Int) -> [(mode: String, label: String, description: String)] {
        let sessions = matched == 0
            ? "Every meeting they appear in is deleted, recordings included."
            : matched == 1
                ? "The meeting they appear in is deleted, recordings included."
                : "All \(matched) meetings they appear in are deleted, recordings included."
        return [
            ("replace", "Replace the name", "Their lines stay, attributed to \(replacementSpeaker). The meetings still read."),
            ("removeLines", "Remove their lines", "Everything they said leaves the transcripts and the outcomes are rewritten."),
            ("deleteSessions", "Remove whole meetings", sessions),
        ]
    }

    static func heldSentence(_ held: Int) -> String {
        if held == 0 { return "Nothing is on hold, so every match will be acted on." }
        return "\(plural(held, "meeting", "meetings")) on hold will be skipped and listed in the receipt. A legal hold outranks a deletion request."
    }

    static func applyLabel(mode: String, counts: ErasureCounts) -> String {
        if counts.sessions == 0 { return "Clean up the other records" }
        let meetings = plural(counts.sessions, "meeting", "meetings")
        switch mode {
        case "replace": return "Replace the name in \(meetings)"
        case "removeLines": return "Remove their lines from \(meetings)"
        default: return "Delete \(meetings)"
        }
    }

    static func canApplyErasure(_ c: ErasureCounts) -> Bool { c.sessions > 0 || c.voicePrints > 0 || c.otherRecords > 0 }

    private static func isAre(_ n: Int) -> String { n == 1 ? "is" : "are" }
    private static func heldNote(_ held: Int) -> String {
        held > 0 ? " \(plural(held, "meeting", "meetings")) on hold \(isAre(held)) skipped." : ""
    }
    private static func alsoNote(_ c: ErasureCounts) -> String {
        var parts: [String] = []
        if c.voicePrints > 0 { parts.append("\(plural(c.voicePrints, "voice print", "voice prints")) \(isAre(c.voicePrints)) deleted.") }
        if c.otherRecords > 0 {
            parts.append("\(plural(c.otherRecords, "other record", "other records")) outside meetings \(isAre(c.otherRecords)) cleaned.")
        }
        return parts.map { " \($0)" }.joined()
    }

    static func erasureConfirmCopy(mode: String, name: String, counts: ErasureCounts) -> (heading: String, body: String, confirmLabel: String) {
        let confirm = applyLabel(mode: mode, counts: counts)
        let sessions = plural(counts.sessions, "meeting", "meetings")
        let tail = "\(alsoNote(counts))\(heldNote(counts.held)) This cannot be undone."
        switch mode {
        case "replace":
            return ("Replace the name?", "\(name) becomes \(replacementSpeaker) in \(sessions).\(tail)", confirm)
        case "removeLines":
            return ("Remove \(plural(counts.lines, "line", "lines"))?",
                    "Everything \(name) said in \(sessions) leaves the transcripts, and the outcomes are rewritten.\(tail)", confirm)
        default:
            let which = counts.sessions == 1 ? "The meeting" : "The \(counts.sessions) meetings"
            return ("Delete \(sessions)?",
                    "\(which) \(name) appears in, with recordings, transcripts and outcomes, \(isAre(counts.sessions)) deleted.\(tail) Anything already sent stays where it went.",
                    confirm)
        }
    }

    static func receiptSentence(_ r: ErasureReceipt) -> String {
        let sessions = plural(r.sessionsActed, "meeting", "meetings")
        let voicePrints: String? = r.voicePrintsDeleted == 0 ? nil
            : r.voicePrintsDeleted == 1 ? "voice print deleted" : "\(r.voicePrintsDeleted) voice prints deleted"
        var main: String
        var separateVoicePrints = voicePrints
        switch r.mode {
        case "replace":
            if r.sessionsActed == 0 {
                main = voicePrints.map(sentenceCase) ?? "Nothing was changed"
            } else {
                main = "Name replaced with \(replacementSpeaker) in \(sessions)\(voicePrints.map { "; \($0)" } ?? "")"
            }
            separateVoicePrints = nil
        case "removeLines":
            let lines = "\(plural(r.linesRemoved, "line", "lines")) removed from \(sessions)"
            main = r.outcomesQueued > 0 ? "\(lines); \(plural(r.outcomesQueued, "outcome", "outcomes")) queued for rewriting" : lines
        default:
            main = r.sessionsActed == 1 ? "1 meeting and its recording deleted" : "\(sessions) and their recordings deleted"
        }
        let skipped = r.skippedHeld.count
        var out = ["\(main)."]
        if let v = separateVoicePrints { out.append("\(sentenceCase(v)).") }
        if r.otherRecordsScrubbed > 0 { out.append("\(plural(r.otherRecordsScrubbed, "other record", "other records")) outside meetings cleaned.") }
        if skipped > 0 { out.append("\(plural(skipped, "meeting", "meetings")) skipped — on legal hold.") }
        if r.outcomesBlanked > 0 {
            out.append("\(plural(r.outcomesBlanked, "outcome", "outcomes")) could not be rewritten and \(r.outcomesBlanked == 1 ? "was" : "were") cleared.")
        }
        if !r.complete { out.append("Not finished: run the request again to finish it.") }
        return out.joined(separator: " ")
    }

    static func receiptTitle(_ mode: String) -> String {
        switch mode {
        case "replace": return "Name replaced"
        case "removeLines": return "Lines removed"
        default: return "Meetings deleted"
        }
    }

    static func receiptSkippedLine(_ r: ErasureReceipt) -> String? {
        r.skippedHeld.isEmpty ? nil : "On hold: \(r.skippedHeld.map { $0.title }.joined(separator: ", "))"
    }

    // MARK: Processing record
    static func transcriptionLabel(_ t: RecordTranscription) -> String {
        // One session: the engine(s) that read it, with the language(s), e.g. "Whisper + hviske (Danish), read in Danish and English".
        if !t.engines.isEmpty {
            let codes = (t.language ?? "").split(separator: ",").map(String.init).filter { !$0.isEmpty }
            let language = codes.isEmpty ? "" : ", read in \(MeetingLanguage.names(codes))"
            return "\(sentenceCase(t.engine))\(language)"
        }
        if t.model.isEmpty { return sentenceCase(t.engine) }
        if t.engine.isEmpty || t.model.lowercased().contains(t.engine.lowercased()) { return t.model }
        return "\(sentenceCase(t.engine)) \(t.model)"
    }

    static func outcomeModelLabel(_ o: RecordOutcome) -> String? {
        if o.provider.isEmpty { return nil }
        if builtInProviders.contains(o.provider.lowercased()) {
            return o.model.isEmpty ? "the built-in model" : "the built-in model \(o.model)"
        }
        let label = providerLabel(o.provider)
        return o.model.isEmpty ? label : "\(o.model) through \(label)"
    }

    /// What is true when audio is processed by Skjald Cloud (`processOn == "cloud"`). Same words as the web's privacy.ts.
    static let cloudProcessingSentence = "The audio is uploaded to Skjald Cloud, which sends it in pieces to OpenRouter to be transcribed and the outcome written."
    static let cloudRegionSentence = "Not pinned to a region: processing is not limited to the EU."

    private static func processingSentence(_ r: ProcessingRecord, device: String) -> String {
        if r.processOn == "cloud" { return "Off this \(device), by Skjald Cloud. \(cloudProcessingSentence)" }
        let transcription = transcriptionLabel(r.transcription)
        let outcome = outcomeModelLabel(r.outcome)
        let t = r.transcription, o = r.outcome
        if t.onDevice && o.onDevice {
            return outcome.map { "On this \(device). Transcription with \(transcription), outcomes with \($0)." }
                ?? "On this \(device). Transcription with \(transcription). No outcome model is set up."
        }
        let first = t.onDevice
            ? "Transcription on this \(device) with \(transcription)."
            : "Transcription with \(transcription), off this \(device)."
        let second: String
        if o.onDevice {
            second = outcome.map { "Outcomes on this \(device) with \($0)." } ?? "No outcome model is set up."
        } else {
            second = "Outcomes off this \(device), with \(outcome ?? "")."
        }
        return "\(first) \(second)"
    }

    private static func periodPhrase(_ period: String) -> String { periodLabel(period).lowercased() }

    static func storageSentence(_ r: ProcessingRecord, device: String) -> String {
        let audio = r.retention.audio, text = r.retention.text
        let data: String
        if r.encryptedAtRest == true {
            let by = r.encryptedAtRestBy == "fileVault" ? " by FileVault" : r.encryptedAtRestBy == "dataProtection" ? " by iOS Data Protection" : ""
            data = "Application data, encrypted at rest\(by)."
        } else if r.encryptedAtRest == false && r.encryptedAtRestBy == "passcode" {
            data = "Application data on this \(device). Set a passcode so iOS can encrypt what is stored on this \(device)."
        } else if r.encryptedAtRest == false {
            data = "Application data on this \(device). The disk is not encrypted."
        } else {
            data = "Application data on this \(device)."
        }
        let recordings = audio == "keep" ? "Recordings are kept." : "Recordings deleted after \(periodPhrase(audio))."
        let transcripts = text == "keep" ? "Transcripts are kept." : "Transcripts deleted after \(periodPhrase(text))."
        return "\(data) \(recordings) \(transcripts)"
    }

    private static func hasOtherRecipients(_ r: ProcessingRecord) -> Bool {
        !r.destinations.isEmpty || r.outcome.sendsTranscriptOffDevice || !r.transcription.onDevice
    }

    private static func destinationLabel(_ d: RecordDestination) -> String {
        "\(d.name) (\(d.host), \(d.sendsTranscript ? "outcome and transcript" : "outcome only"))"
    }

    private static func recipientsSentence(_ r: ProcessingRecord) -> String {
        let cloud = r.processOn == "cloud"
        if !cloud && !hasOtherRecipients(r) { return "None. No processor, no sub-processor, nothing transferred at all." }
        var parts: [String] = []
        if cloud {
            parts.append("Skjald Cloud receives the audio. It uses OpenRouter as a sub-processor, which may pass requests to an upstream model provider it chooses. The transcript text goes to a language model to write the outcome.")
        }
        if !r.transcription.onDevice && !cloud { parts.append("\(sentenceCase(r.transcription.engine)) receives the audio to transcribe it.") }
        if r.outcome.sendsTranscriptOffDevice && !cloud {
            parts.append("\(sentenceCase(providerLabel(r.outcome.provider))) receives the transcript text to write outcomes.")
        }
        if !r.destinations.isEmpty {
            parts.append("Where you send a session: \(r.destinations.map(destinationLabel).joined(separator: "; ")).")
        }
        return parts.joined(separator: " ")
    }

    private static func transfersSentence(_ r: ProcessingRecord) -> String {
        if r.processOn == "cloud" { return "\(cloudRegionSentence) Skjald cannot tell which country the providers process it in." }
        return hasOtherRecipients(r)
            ? "To the recipients above. Skjald cannot tell which country they process it in."
            : "None. There is no third country to assess."
    }

    private static func trainingSentence(_ r: ProcessingRecord) -> String {
        if r.processOn == "cloud" {
            return "Skjald never trains anything on your audio or text. What OpenRouter and the model providers do with it is under their own terms."
        }
        return hasOtherRecipients(r)
            ? "Skjald never trains anything on your audio or text. What the recipients above do with it is under their own terms."
            : "Your audio and text never train anything, here or elsewhere."
    }

    private static func legalBasisSentence(_ r: ProcessingRecord) -> String {
        let base = "Your own notes: legitimate interest. Participants: consent where the country requires it."
        var seen: [String] = []
        for region in r.consentRegionsUsed where !seen.contains(region) { seen.append(region) }
        return seen.isEmpty ? base : "\(base) Consent rules applied: \(seen.joined(separator: ", "))."
    }

    /// "You. ...": who is the controller. A person with Cloud connected has an account, and the meetings they send
    /// to Skjald Cloud are processed on their behalf by the service. Sessions they keep on the device still never
    /// reach Skjald, so the row must not claim there is no account when there is one.
    private static func controllerSentence(_ r: ProcessingRecord, cloudConnected: Bool) -> String {
        if r.processOn == "cloud" {
            return "You. Skjald Cloud, our service in Germany, processes this meeting on your behalf."
        }
        if cloudConnected {
            return "You. Skjald Cloud, our service in Germany, processes meetings you send to it on your behalf. It cannot see the sessions you keep on this \(r.deviceKind)."
        }
        return "You. Skjald has no account and cannot see a single session."
    }

    /// The Processing record card's seven rows. `cloudConnected` is true while a person is signed in to Skjald
    /// Cloud (or connected with a beta key): the Controller row then names the service and where it runs, because
    /// "Skjald has no account" is not true for them.
    static func processingRecordRows(_ r: ProcessingRecord, cloudConnected: Bool = false) -> [(title: String, description: String)] {
        let device = r.deviceKind
        return [
            ("Controller", controllerSentence(r, cloudConnected: cloudConnected)),
            ("Processing", processingSentence(r, device: device)),
            ("Legal basis", legalBasisSentence(r)),
            ("Storage", storageSentence(r, device: device)),
            ("Recipients", recipientsSentence(r)),
            ("Transfers", transfersSentence(r)),
            ("Training", trainingSentence(r)),
        ]
    }

    // MARK: Audit trail
    private static func detail(_ event: AuditEvent) -> [String: Any] {
        (try? JSONSerialization.jsonObject(with: Data(event.detailJson.utf8))) as? [String: Any] ?? [:]
    }
    private static func number(_ d: [String: Any], _ k: String) -> Int? { (d[k] as? NSNumber).flatMap { $0 is Bool ? nil : $0.intValue } }
    private static func text(_ d: [String: Any], _ k: String) -> String? { (d[k] as? String).flatMap { $0.isEmpty ? nil : $0 } }
    private static func flag(_ d: [String: Any], _ k: String) -> Bool? { d[k] as? Bool }
    private static func list(_ d: [String: Any], _ k: String) -> [String] { (d[k] as? [Any])?.compactMap { $0 as? String } ?? [] }
    private static func join(_ parts: [String?]) -> String { parts.compactMap { $0 }.joined(separator: " · ") }

    private static func outcomeWhere(_ d: [String: Any]) -> String? {
        let provider = text(d, "provider")
        if flag(d, "onDevice") == true { return "local model" }
        return provider.map(providerLabel)
    }

    private static func outcomeHeading(_ status: String?) -> String {
        switch status {
        case "completed": return "Outcome written"
        case "failed", "error": return "Outcome failed"
        case "cancelled": return "Outcome cancelled"
        default: return "Outcome being written"
        }
    }

    /// "Session started · da, en", "Transcribed · 118 lines", "Outcome sent to Maskin · text only".
    static func auditSentence(_ event: AuditEvent) -> String {
        let d = detail(event)
        switch event.kind {
        case "started":
            let languages = list(d, "languages")
            return join([text(d, "source") == "import" ? "Session imported" : "Session started",
                         languages.isEmpty ? nil : languages.joined(separator: ", ")])
        case "consent":
            let agreed = number(d, "agreed"), participants = number(d, "participants")
            return join(["Consent announced", text(d, "region"),
                         (agreed != nil && participants != nil) ? "\(agreed!)/\(participants!) agreed" : nil])
        case "transcribed":
            let status = text(d, "status"), lines = number(d, "lines")
            if status == "failed" { return join(["Transcription failed", text(d, "failure")]) }
            return join([status == "partial" ? "Transcribed in part" : "Transcribed",
                         lines.map { plural($0, "line", "lines") }, text(d, "model")])
        case "edited":
            return join(["Transcript corrected", number(d, "lines").map { plural($0, "line", "lines") }])
        case "outcomeWritten":
            let notes = number(d, "notesMerged")
            return join([outcomeHeading(text(d, "status")), outcomeWhere(d),
                         (notes ?? 0) > 0 ? "\(plural(notes!, "note", "notes")) merged" : nil])
        case "outcomeSent":
            let destination = text(d, "destination") ?? "a destination"
            let status = text(d, "status"), attempts = number(d, "attempts")
            let thing = text(d, "event") == "transcription.completed" ? "Transcript" : "Outcome"
            if status == "success" {
                return join(["\(thing) sent to \(destination)",
                             text(d, "sent") == "withTranscript" ? "with transcript" : "text only",
                             flag(d, "consentIncluded") == true ? "consent included" : nil])
            }
            if status == "pending" { return "\(thing) waiting to be sent to \(destination)" }
            return join(["\(thing) could not be sent to \(destination)", (attempts ?? 0) > 1 ? "\(attempts!) attempts" : nil])
        case "erased":
            if flag(d, "held") == true { return "Erasure request skipped · on legal hold" }
            let lines = number(d, "linesRemoved"), mentions = number(d, "mentionsReplaced")
            return join([text(d, "mode") == "removeLines" ? "Lines removed" : "Name replaced",
                         (lines ?? 0) > 0 ? plural(lines!, "line", "lines") : nil,
                         (mentions ?? 0) > 0 ? "\(plural(mentions!, "mention", "mentions")) replaced" : nil])
        default:
            return event.kind
        }
    }

    // MARK: Send to (destinations.ts)
    static let sendToIntro = "Every finished outcome goes to the places switched on. Audio is never sent to them."
    static let noDestinationsTitle = "No apps connected."
    static let noDestinationsBody = "Add a webhook or connect Maskin to send an outcome with one tap. Copy and PDF work without."
    static let maskinPromise = "Actions and decisions become agent tasks; text only, never the audio."

    /// "hooks.pipedrive.com/v1/…/skjald" - host, first and last path segment.
    static func shortUrl(_ url: String) -> String {
        guard let u = URL(string: url), let host = u.host else { return url }
        let hostPart = u.port.map { "\(host):\($0)" } ?? host
        let parts = u.path.split(separator: "/").map(String.init)
        if parts.isEmpty { return hostPart }
        if parts.count <= 2 { return "\(hostPart)/\(parts.joined(separator: "/"))" }
        return "\(hostPart)/\(parts[0])/…/\(parts[parts.count - 1])"
    }

    static func whatIsSent(_ d: SettingsDestination) -> String { d.sendTranscript ? "Outcome + transcript" : "Outcome" }

    /// "last send failed 502, retrying", else nil.
    static func lastSendFailure(_ d: SettingsDestination) -> String? {
        guard let last = d.lastResult, !last.ok else { return nil }
        let code = last.responseStatusCode.map { " \($0)" } ?? ""
        return "last send failed\(code), \(last.status == "pending" ? "retrying" : "no more retries")"
    }

    static func destinationDetail(_ d: SettingsDestination) -> (text: String, failed: Bool) {
        let base = "\(shortUrl(d.url)) · \(whatIsSent(d))"
        if let failure = lastSendFailure(d) { return ("\(base) · \(failure)", true) }
        return (base, false)
    }

    static func destinationKindLine(_ d: SettingsDestination) -> String? {
        let name = d.name.lowercased()
        if name.contains("maskin") { return "Actions become agent tasks" }
        if name.contains("pipedrive") { return d.sendTranscript ? "Webhook, outcome and transcript" : "Webhook, outcome only" }
        return nil
    }

    static func maskinDestination(_ all: [SettingsDestination]) -> SettingsDestination? {
        all.first { $0.name.lowercased().contains("maskin") }
    }

    /// The Connect card shows while Maskin is not connected, and again, as Reconnect, while its last send failed
    /// (a reconnect is what fixes a secret Maskin no longer accepts).
    static func maskinNeedsConnect(_ all: [SettingsDestination]) -> Bool {
        guard let maskin = maskinDestination(all) else { return true }
        return lastSendFailure(maskin) != nil
    }

    static func maskinDescription(_ d: SettingsDestination?) -> String {
        guard let d else {
            return "Not connected. Actions and decisions from an outcome can become agent tasks in your Maskin workspace."
        }
        var line = "Connected · \(shortUrl(d.url)). \(maskinPromise)"
        if let failure = lastSendFailure(d) { line += " \(sentenceCase(failure))." }
        return line
    }

    // MARK: Languages
    struct LanguageOption: Hashable { let code: String; let label: String }

    /// Codes must stay in sync with `language_name_from_code` in the summary processor.
    static let languageOptions: [LanguageOption] = [
        .init(code: "en", label: "English"), .init(code: "zh", label: "Chinese"),
        .init(code: "zh-tw", label: "Traditional Chinese"), .init(code: "de", label: "German"),
        .init(code: "es", label: "Spanish"), .init(code: "ru", label: "Russian"), .init(code: "ko", label: "Korean"),
        .init(code: "fr", label: "French"), .init(code: "ja", label: "Japanese"), .init(code: "pt", label: "Portuguese"),
        .init(code: "it", label: "Italian"), .init(code: "nl", label: "Dutch"), .init(code: "pl", label: "Polish"),
        .init(code: "ar", label: "Arabic"), .init(code: "hi", label: "Hindi"), .init(code: "ta", label: "Tamil"),
        .init(code: "tr", label: "Turkish"), .init(code: "vi", label: "Vietnamese"), .init(code: "th", label: "Thai"),
        .init(code: "id", label: "Indonesian"), .init(code: "sv", label: "Swedish"), .init(code: "cs", label: "Czech"),
        .init(code: "da", label: "Danish"), .init(code: "fi", label: "Finnish"), .init(code: "el", label: "Greek"),
        .init(code: "he", label: "Hebrew"), .init(code: "hu", label: "Hungarian"), .init(code: "no", label: "Norwegian"),
        .init(code: "ro", label: "Romanian"), .init(code: "uk", label: "Ukrainian"),
    ]

    static func labelForCode(_ code: String) -> String { languageOptions.first { $0.code == code }?.label ?? code }

    /// The prototype's outcome languages, each in its own name. `auto` writes in the transcript's language.
    static let outcomeChipOptions: [(value: String, label: String, code: String?)] = [
        ("auto", "Auto", nil), ("da", "Dansk", "da"), ("en", "English", "en"), ("de", "Deutsch", "de"),
    ]
    static let outcomeOther = "other"

    /// The options for the pinned outcome language (nil is Auto) and the selected value.
    static func outcomeChips(pinned: String?) -> (options: [(value: String, label: String)], value: String) {
        let known = outcomeChipOptions.first { $0.code == pinned }
        var options = outcomeChipOptions.map { (value: $0.value, label: $0.label) }
        let otherLabel = known != nil ? "Other…" : labelForCode(pinned ?? "")
        options.append((outcomeOther, otherLabel))
        return (options, known?.value ?? outcomeOther)
    }

    /// The language an option stands for: `.some(nil)` is Auto, `nil` is the "Other…" option.
    static func outcomeChipCode(_ value: String) -> String?? {
        if value == outcomeOther { return nil }
        return outcomeChipOptions.first { $0.value == value }.map { $0.code }
    }

    static let sameAsMeeting = "Same as the meeting"

    static func outcomeLanguageOptions(_ options: [(value: String, label: String)]) -> [(value: String, label: String, description: String?)] {
        options.map { option in
            if option.value == "auto" { return (option.value, sameAsMeeting, nil) }
            if option.value == outcomeOther && option.label == "Other…" { return (option.value, option.label, "Pick from the full list.") }
            return (option.value, option.label, nil)
        }
    }

    /// "Spoken in" (MEETING_LANGUAGES): the language people speak in meetings.
    static let meetingLanguages: [(id: String, label: String, sub: String)] = [
        ("auto", "Auto-detect", "Follows whoever speaks."),
        ("da", "Dansk", "Everything is read as Danish."),
        ("en", "English", "Everything is read as English."),
        ("de", "Deutsch", "Everything is read as German."),
    ]

    // MARK: Vocabulary (vocabulary.ts)
    static func normalizeTerm(_ raw: String) -> String {
        raw.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }
    static func sameTerm(_ a: String, _ b: String) -> Bool { normalizeTerm(a).lowercased() == normalizeTerm(b).lowercased() }
    static func findTerm(_ terms: [VocabularyTerm], _ raw: String, except: String? = nil) -> VocabularyTerm? {
        terms.first { $0.id != except && sameTerm($0.term, raw) }
    }
    static func sortTerms(_ terms: [VocabularyTerm]) -> [VocabularyTerm] {
        terms.sorted { $0.term.compare($1.term, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedAscending }
    }
    static func withTerm(_ terms: [VocabularyTerm], _ entry: VocabularyTerm) -> [VocabularyTerm] {
        sortTerms(terms.filter { $0.id != entry.id && !sameTerm($0.term, entry.term) } + [entry])
    }

    // MARK: Calendar (appleCalendars.ts)
    static func calendarNote(_ kind: String) -> String? {
        if kind == "subscription" { return "Subscribed. Off by default." }
        if kind == "birthday" { return "Birthdays. Off by default." }
        return nil
    }

    static let unknownSource = "Other"

    // MARK: Notifications
    static func remindersOffCopy(denied: Bool) -> (title: String, body: String)? {
        guard denied else { return nil }
        return ("Reminders are off",
                "Skjald cannot notify you while notifications are refused. Turn them on in Settings › Notifications › Skjald. Recording still works.")
    }

    static let reminderOptions: [(value: String, label: String)] = [("off", "Off"), ("5", "5 min"), ("10", "10 min"), ("15", "15 min")]

    // MARK: Plan (plan.ts) — the offer card. Skjald Cloud is on (the Account page and sign-in exist), but first
    // run still offers only "On this phone" (`PlanConfig.cloudPlansForSale` is false).
    static let cloudPriceKr = 39
    static let cloudWordsIncluded = 100_000
    static let planCardEyebrow = "Skjald Cloud"
    static let planBillingNote =
        "Billed by Apple to your Apple Account. Renews every month until you cancel, which you can do any time in iOS Settings. Free keeps everything on the device."
    static let planTeamLabel = "Team and Enterprise"
    static let cloudNotAvailableNote = "Sync and the larger model are not available yet."
    static let termsLabel = "Terms of Use"
    static let privacyLabel = "Privacy Policy"
    /// Apple requires both to be working links on a subscription's screen (App Review 3.1.2). The Terms are
    /// Apple's standard licence agreement until Skjald has its own; swap the address then.
    static let termsURL = URL(string: "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/")!
    static let privacyURL = URL(string: "https://skjald.app/privacy")!

    static func formatWords(_ words: Int) -> String {
        let digits = String(max(0, words))
        var out = ""
        for (i, ch) in digits.reversed().enumerated() {
            if i > 0 && i % 3 == 0 { out.append("\u{202F}") }
            out.append(ch)
        }
        return String(out.reversed())
    }

    static func hoursEstimate(_ words: Int) -> Int { Int((Double(words) * 11 / Double(cloudWordsIncluded)).rounded()) }

    static func cardPrice(_ price: String?) -> String { price ?? "\(cloudPriceKr) kr" }
    static func subscribeLabel(_ price: String?) -> String { "Subscribe · \(cardPrice(price)) a month" }

    static func subscriptionDisclosure(price: String?) -> [String] {
        [
            "Skjald Cloud is an auto-renewing monthly subscription\(price.map { " at \($0) a month" } ?? "").",
            "Payment is charged to your Apple ID account when you confirm the purchase.",
            "The subscription renews automatically unless it is cancelled at least 24 hours before the end of the current period. Your account is charged for the renewal within 24 hours before the period ends.",
            "Manage or cancel it any time in Settings > Apple ID > Subscriptions.",
        ]
    }
}
