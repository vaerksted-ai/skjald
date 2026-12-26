import Foundation

// The Session screen's wording and small rules, ported one for one from the web app
// (frontend/src/components/session/{sessionFormat,outcomeView,lineCorrection,speakerNames,
// transcriptRows}.ts and components/ios/session/IosTagPicker.tsx). Free of SwiftUI so they run in
// scripts/test-session-swift.sh without a device.

/// The fixed voice of the person recording (`speaker-me` in the database).
let sessionMeSpeakerId = "speaker-me"

enum SessionLogic {
    /// The summary's paragraphs: split on blank lines, trimmed, none empty. A single line break inside one stays.
    static func paragraphs(_ text: String) -> [String] {
        text.components(separatedBy: "\n\n")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    // MARK: sessionFormat.ts

    /// "12:41", or "1:02:41" past an hour; empty when the moment is unknown (a note typed after the
    /// recording has t -1).
    static func formatMoment(_ t: Double?) -> String {
        guard let t, t.isFinite, t >= 0 else { return "" }
        let s = Int(t.rounded(.down))
        let h = s / 3600
        func pad(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }
        let rest = "\(pad((s % 3600) / 60)):\(pad(s % 60))"
        return h > 0 ? "\(h):\(rest)" : rest
    }

    /// The disc's letter: a name's first letter, or what follows "Speaker" in a placeholder.
    static func speakerInitial(_ name: String, named: Bool) -> String {
        if named { return name.first.map { String($0).uppercased() } ?? "" }
        var rest = name
        if rest.hasPrefix("Speaker") {
            rest = String(rest.dropFirst("Speaker".count)).trimmingCharacters(in: .whitespaces)
        }
        return String(rest.prefix(2))
    }

    // MARK: outcomeView.ts

    private static let dayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US")
        f.dateFormat = "EEEE d MMMM"
        return f
    }()

    /// "Monday 27 September · 52 min"; the length is left out when it is not known.
    static func outcomeWhen(startedAt: String, duration: Double?) -> String {
        let day = Formatting.date(startedAt).map { dayFormatter.string(from: $0) } ?? ""
        if let duration, duration > 0 { return "\(day) · \(max(1, Int((duration / 60).rounded()))) min" }
        return day
    }

    /// The cyan tag after the date line: "ON DEVICE" / "CLOUD", or nil when the core has no record.
    static func processedOnTag(_ processedOn: String?) -> String? {
        switch processedOn {
        case "device": return "ON DEVICE"
        case "cloud": return "CLOUD"
        default: return nil
        }
    }

    struct Doubt: Equatable {
        let lineId: String
        let t: Double?
        let word: String
        let text: String
    }

    /// The lowest-confidence uncorrected line that names the word it doubted, for the inline "did you
    /// mean" card. Ties go to the earlier line.
    static func pickDoubt(_ lines: [SessionLine]) -> Doubt? {
        var best: SessionLine?
        for line in lines {
            guard isFlagged(line), let word = line.uncertainWord, !word.trimmingCharacters(in: .whitespaces).isEmpty else { continue }
            let score = line.confidence.map(Double.init) ?? .infinity
            let bestScore = best?.confidence.map(Double.init) ?? .infinity
            if best == nil || score < bestScore { best = line }
        }
        guard let best, let word = best.uncertainWord else { return nil }
        return Doubt(lineId: best.id, t: best.t, word: word.trimmingCharacters(in: .whitespaces), text: best.text)
    }

    /// A capitalised word in the middle of a line reads as a name; anything else is "a word".
    static func looksLikeName(_ word: String, lineText: String) -> Bool {
        guard let first = word.unicodeScalars.first, CharacterSet.uppercaseLetters.contains(first) else { return false }
        let start = lineText.drop { $0.isWhitespace }.lowercased()
        return !start.hasPrefix(word.lowercased())
    }

    /// "One name I was not sure about at 33:08. Did you mean" (the options follow).
    static func doubtPrompt(_ doubt: Doubt) -> String {
        let kind = looksLikeName(doubt.word, lineText: doubt.text) ? "name" : "word"
        let at = (doubt.t != nil && doubt.t! >= 0) ? " at \(formatMoment(doubt.t))" : ""
        return "One \(kind) I was not sure about\(at). Did you mean"
    }

    /// Every uncorrected line that doubted the same word, so one choice fixes the meeting.
    static func linesToFix(_ lines: [SessionLine], word: String) -> [SessionLine] {
        let wanted = word.trimmingCharacters(in: .whitespaces).lowercased()
        return lines.filter { isFlagged($0) && $0.uncertainWord?.trimmingCharacters(in: .whitespaces).lowercased() == wanted }
    }

    /// What the card says after a choice.
    static func fixedConfirmation(_ choice: String) -> String {
        "Fixed. It is \(choice) everywhere now, and I will remember it."
    }

    /// "42%".
    static func shareLabel(_ share: Double) -> String {
        "\(Int((min(1, max(0, share)) * 100).rounded()))%"
    }

    // MARK: transcriptRows.ts

    /// "1 min 40", "40 s".
    static func gapLength(_ seconds: Double) -> String {
        let m = Int(seconds / 60)
        let s = Int((seconds.truncatingRemainder(dividingBy: 60)).rounded())
        if m == 0 { return "\(s) s" }
        return s != 0 ? "\(m) min \(s)" : "\(m) min"
    }

    enum TranscriptRow {
        case line(SessionLine, next: Double?)
        case gap(key: String, label: String)
    }

    /// "3 words corrected in this meeting", shown under the transcript so the person sees their corrections
    /// add up. Nothing (nil) when no word was corrected.
    static func correctedWordsLine(_ count: UInt32) -> String? {
        switch count {
        case 0: return nil
        case 1: return "1 word corrected in this meeting."
        default: return "\(count) words corrected in this meeting."
        }
    }

    /// Every line, with the gaps ("Gap · 1 min 40 · call") placed where they happened. `next` is the
    /// moment of the following timed line, so the player can tell which line is being said.
    static func transcriptRows(lines: [SessionLine], gaps rawGaps: [SessionGap]) -> [TranscriptRow] {
        let gaps = rawGaps.sorted { $0.t < $1.t }
        var rows: [TranscriptRow] = []
        var g = 0
        func gapRow(_ i: Int) -> TranscriptRow {
            .gap(key: "gap-\(i)", label: "Gap · \(gapLength(gaps[i].duration)) · \(gaps[i].reason)")
        }
        for (i, line) in lines.enumerated() {
            while g < gaps.count, let t = line.t, gaps[g].t <= t {
                rows.append(gapRow(g)); g += 1
            }
            let next = lines.dropFirst(i + 1).first(where: { $0.t != nil })?.t
            rows.append(.line(line, next: next))
        }
        while g < gaps.count { rows.append(gapRow(g)); g += 1 }
        return rows
    }

    // MARK: lineCorrection.ts

    /// A corrected line is never flagged again, whatever the engine thought of the original.
    static func isFlagged(_ line: SessionLine) -> Bool { line.lowConfidence && !line.edited }

    /// "edited", or "low confidence" for an uncorrected uncertain line; nothing otherwise.
    static func lineMarker(_ line: SessionLine) -> String? {
        if line.edited { return "edited" }
        return line.lowConfidence ? "low confidence" : nil
    }

    /// The row's action: "Check" for a line the engine was unsure of, "Edit" for the rest.
    static func lineAction(_ line: SessionLine) -> String { isFlagged(line) ? "Check" : "Edit" }

    /// "Low confidence · 41%"; without a score, just "Low confidence".
    static func confidenceLabel(_ confidence: Float?) -> String {
        guard let c = confidence, c.isFinite else { return "Low confidence" }
        return "Low confidence · \(Int((min(1, max(0, c)) * 100).rounded()))%"
    }

    /// The sentence in the dialog's uncertain box.
    static func uncertainNote(confidence: Float?, heard: String?, hasOptions: Bool, picked: Bool) -> String {
        if picked { return "Corrected by you." }
        var parts = ["\(confidenceLabel(confidence))."]
        if let heard, !heard.isEmpty { parts.append("It heard \u{201C}\(heard)\u{201D}.") }
        if hasOptions { parts.append("Did it mean one of these?") }
        return parts.joined(separator: " ")
    }

    private static func isWordScalar(_ s: Unicode.Scalar) -> Bool {
        // \p{L}\p{N} in the web code; alphanumerics is the same set plus combining marks.
        CharacterSet.alphanumerics.contains(s)
    }

    private static func isWord(_ text: [Unicode.Scalar], at index: Int) -> Bool {
        index >= 0 && index < text.count && isWordScalar(text[index])
    }

    private static func lowered(_ s: String) -> [Unicode.Scalar] { Array(s.lowercased().unicodeScalars) }

    /// The index of `word` in `text` as a whole word (not inside another), preferring an exact-case
    /// match. Indices are Unicode scalars.
    private static func findWord(_ text: [Unicode.Scalar], _ word: [Unicode.Scalar], lowerText: [Unicode.Scalar], lowerWord: [Unicode.Scalar]) -> Int? {
        for (hay, needle) in [(text, word), (lowerText, lowerWord)] {
            if needle.count != word.count || hay.count != text.count || needle.isEmpty { continue }
            var from = 0
            while from + needle.count <= hay.count {
                var found: Int?
                var i = from
                while i + needle.count <= hay.count {
                    if Array(hay[i..<(i + needle.count)]) == needle { found = i; break }
                    i += 1
                }
                guard let at = found else { break }
                if !isWord(text, at: at - 1), !isWord(text, at: at + word.count) { return at }
                from = at + 1
            }
        }
        return nil
    }

    /// Puts the chosen suggestion where the uncertain word stands. `replacing` lists what may be
    /// there, most recent first (the earlier choice, then what was heard); the first one found is
    /// replaced. Text that holds none of them is returned unchanged - the person has rewritten it.
    static func applyChoice(_ text: String, replacing: [String?], choice: String) -> String {
        let scalars = Array(text.unicodeScalars)
        let lowerText = lowered(text)
        for case let word? in replacing {
            if word.isEmpty { continue }
            let w = Array(word.unicodeScalars)
            if let at = findWord(scalars, w, lowerText: lowerText, lowerWord: lowered(word)) {
                var out = String.UnicodeScalarView()
                out.append(contentsOf: scalars[0..<at])
                out.append(contentsOf: choice.unicodeScalars)
                out.append(contentsOf: scalars[(at + w.count)...])
                return String(out)
            }
        }
        return text
    }

    /// What the dialog hands back on Save.
    struct EditResult {
        var text: String
        var speakerId: String?
        var everyLineFromVoice: Bool
        /// Set only when a suggestion was chosen. Otherwise the preference decides.
        var addToVocabulary: Bool?
    }

    struct CorrectionPlan {
        struct RenameVoice: Equatable { let speakerId: String; let name: String }
        struct Edit: Equatable { let text: String?; let speakerId: String?; let addToVocabulary: Bool? }
        /// "Every line from this voice": rename this voice.
        var renameVoice: RenameVoice?
        /// The single-line overlay, or nil when nothing on the line changes.
        var edit: Edit?
    }

    /// What a Save does. Renaming the voice replaces the per-line speaker override; the text, if it
    /// changed, is still its own overlay. `addToVocabulary` travels only with a text change.
    static func planCorrection(originalText: String, originalSpeakerId: String?, result: EditResult, speakers: [SessionSpeaker]) -> CorrectionPlan {
        let text = result.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let textChanged = !text.isEmpty && text != originalText.trimmingCharacters(in: .whitespacesAndNewlines)
        let speakerChanged = result.speakerId != nil && result.speakerId != originalSpeakerId
        let addToVocabulary = textChanged ? result.addToVocabulary : nil

        if speakerChanged, result.everyLineFromVoice, let original = originalSpeakerId {
            let name = speakers.first { $0.id == result.speakerId }?.name
            return CorrectionPlan(
                renameVoice: name.map { .init(speakerId: original, name: $0) },
                edit: textChanged ? .init(text: text, speakerId: nil, addToVocabulary: addToVocabulary) : nil
            )
        }
        if speakerChanged || textChanged {
            return CorrectionPlan(
                renameVoice: nil,
                edit: .init(text: textChanged ? text : nil, speakerId: speakerChanged ? result.speakerId : nil, addToVocabulary: addToVocabulary)
            )
        }
        return CorrectionPlan(renameVoice: nil, edit: nil)
    }

    // MARK: speakerNames.ts

    /// At most this many suggestions are shown above the name field.
    static let maxNameSuggestions = 6
    private static let ownNames: Set<String> = ["you", "me", "myself", "i"]
    private static let removedMarker = "[removed]"

    private static func same(_ a: String, _ b: String) -> Bool {
        a.trimmingCharacters(in: .whitespaces).lowercased() == b.trimmingCharacters(in: .whitespaces).lowercased()
    }

    /// The attendees as names to offer: trimmed, without blanks, without a scrubbed entry, without
    /// the person themself ("You" is never offered), and without repeats. Order is the invite's.
    static func inviteNames(_ attendees: [String]?) -> [String] {
        var kept: [String] = []
        for raw in attendees ?? [] {
            let name = raw.trimmingCharacters(in: .whitespaces)
            if name.isEmpty || name.contains(removedMarker) || ownNames.contains(name.lowercased()) { continue }
            if kept.contains(where: { same($0, name) }) { continue }
            kept.append(name)
        }
        return kept
    }

    /// The one-tap names for the voice being renamed: the invite's names that no other speaker in
    /// this meeting has first, then those another speaker already has (choosing one of those merges
    /// the two voices, so they come last). At most `maxNameSuggestions`.
    static func nameSuggestions(attendees: [String]?, voices: [SessionVoice], renamingId: String?) -> [String] {
        let used = voices.filter { $0.named && $0.id != renamingId }.map(\.name)
        let names = inviteNames(attendees)
        let free = names.filter { n in !used.contains { same($0, n) } }
        let taken = names.filter { n in used.contains { same($0, n) } }
        return Array((free + taken).prefix(maxNameSuggestions))
    }

    struct SpeakerGuess: Equatable { let voiceId: String; let name: String }

    /// Honest auto-suggestion, only where it is nearly certain: exactly two speakers, one of them the
    /// person recording; the invite names exactly one other person; and the other voice has no name
    /// yet. A question for the person, never applied by itself.
    static func singleGuest(speakers: [SessionSpeaker], voices: [SessionVoice], attendees: [String]?) -> SpeakerGuess? {
        guard speakers.count == 2, speakers.filter({ $0.id == sessionMeSpeakerId }).count == 1 else { return nil }
        guard let other = speakers.first(where: { $0.id != sessionMeSpeakerId }),
              let voice = voices.first(where: { $0.id == other.id }), !voice.named else { return nil }
        let guests = inviteNames(attendees)
        guard guests.count == 1 else { return nil }
        let name = guests[0]
        if speakers.contains(where: { same($0.name, name) }) { return nil }
        return SpeakerGuess(voiceId: voice.id, name: name)
    }

    /// "Is this Mette?" and why it is being asked, in the app's voice.
    static func speakerGuessPrompt(_ guess: SpeakerGuess) -> (question: String, reason: String) {
        (
            "Is this \(guess.name)?",
            "I heard two voices, and \(guess.name) is the only other person on the invite. I cannot tell from the voice, so I am asking."
        )
    }

    /// "Is this Mette?" for a voice that sounds like a saved person, with why it is being asked.
    static func voiceSuggestionPrompt(name: String) -> (question: String, reason: String) {
        (
            "Is this \(name)?",
            "It sounds like \(name), but not enough for me to be sure. If you say yes, I learn their voice better for next time."
        )
    }

    // MARK: IosTagPicker.tsx

    /// The tag's rule sentence (design handoff section 9). Rules live on destinations; setting a tag
    /// never sends by itself.
    static func tagRuleLine(tag: String?, rules: [SessionTagRule], desk: Bool = false) -> String? {
        guard let tag else { return nil }
        if let rule = rules.first(where: { $0.autoTag?.lowercased() == tag.lowercased() }) {
            return "\(tag) sends its outcome to \(rule.name) on its own. Change that under \(desk ? "Settings \u{203A} " : "")Destinations."
        }
        return "Nothing is sent for \(tag) unless you \(desk ? "click" : "tap") Send. A new tag starts with no rule."
    }

    // MARK: Outcome tab wording

    /// The text shown in place of the outcome while there is none (OutcomeTab.tsx).
    /// `memoryMB`: the app's memory right now, said when the on-device model could not get the memory it needs.
    static func emptyOutcomeText(status: String, error: String?, memoryMB: Int? = nil) -> String {
        if status == "pending" { return "Writing it up\u{2026}" }
        if status == "failed" {
            var text = "I could not write this up\(FailureText.after(error)). The recording and the transcript are kept."
            if let memoryMB, error?.contains("llama context") == true {
                text += " Skjald is using \(memoryMB) MB, and iOS stops an app near 2,000 MB."
            }
            return text
        }
        if status == "completed" { return "The write-up is saved but I could not read it. Write it up again to retry." }
        return "Nothing has been written for this meeting yet."
    }

    /// The Notes tab's heading and empty line are plain strings in the views.
    static func hasContent(_ outcome: SessionOutcome) -> Bool {
        !outcome.summary.isEmpty || !outcome.decisions.isEmpty || !outcome.actions.isEmpty
    }

    // MARK: To do

    /// "1 of 2", beside the To do heading (drawn uppercase as an eyebrow).
    static func todoProgress(_ actions: [SessionOutcomeItem]) -> String {
        "\(actions.filter(\.done).count) of \(actions.count)"
    }

    /// The keys of the actions an earlier build's per-device ticks (indices) point at; an index past
    /// the end is dropped, a repeated one counts once.
    static func legacyTickKeys(indices: [Int], actions: [SessionOutcomeItem]) -> [String] {
        var seen = Set<String>()
        return indices.compactMap { actions.indices.contains($0) ? actions[$0].id : nil }.filter { seen.insert($0).inserted }
    }
}
