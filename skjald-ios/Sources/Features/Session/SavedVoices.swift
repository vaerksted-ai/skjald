import Foundation

/// A person whose voice is already saved (named in another meeting), offered when naming a voice here.
struct SavedVoiceChoice: Equatable, Identifiable {
    let id: String
    let name: String
    let lines: Int
}

enum SavedVoices {
    /// The saved people to offer for a voice in this meeting: named voices that are not already in it, the owner's "Me" voice left
    /// out, one entry per name (the voice with the most lines when a person was saved twice), the most talkative first.
    static func choices(
        all: [(id: String, name: String, named: Bool, lines: Int)],
        inMeeting: Set<String>,
        meId: String,
        limit: Int = 12
    ) -> [SavedVoiceChoice] {
        var best: [String: SavedVoiceChoice] = [:]
        for voice in all where voice.named && voice.id != meId && !inMeeting.contains(voice.id) {
            let name = voice.name.trimmingCharacters(in: .whitespaces)
            guard !name.isEmpty else { continue }
            let key = name.lowercased()
            if let known = best[key], known.lines >= voice.lines { continue }
            best[key] = SavedVoiceChoice(id: voice.id, name: name, lines: voice.lines)
        }
        let sorted = best.values.sorted { $0.lines != $1.lines ? $0.lines > $1.lines : $0.name < $1.name }
        return Array(sorted.prefix(limit))
    }
}

/// One chip under "People you have saved". The voice the core thinks this one sounds like comes first and
/// is marked, so it can be told apart from the rest.
struct SavedVoiceOption: Equatable, Identifiable {
    let person: SavedVoiceChoice
    let soundsLike: Bool
    var id: String { person.id }
}

/// The wording and ordering of the "Who is this?" sheet (the prototype's `vs*` state). Foundation only.
enum VoiceNaming {
    /// `suggestion` is the saved person the core matched to this voice, if any. It leads the list (added when
    /// the saved list does not carry it), tagged "sounds like".
    static func options(saved: [SavedVoiceChoice], suggestion: (id: String, name: String)?) -> [SavedVoiceOption] {
        guard let suggestion else { return saved.map { SavedVoiceOption(person: $0, soundsLike: false) } }
        let key = suggestion.name.trimmingCharacters(in: .whitespaces).lowercased()
        let match = saved.first { $0.id == suggestion.id || $0.name.lowercased() == key }
            ?? SavedVoiceChoice(id: suggestion.id, name: suggestion.name, lines: 0)
        let rest = saved.filter { $0.id != match.id }
        return [SavedVoiceOption(person: match, soundsLike: true)] + rest.map { SavedVoiceOption(person: $0, soundsLike: false) }
    }

    /// "VOICE 2 OF 3" (the sheet draws it uppercase): only while several voices are being named in a row.
    static func step(done: Int, total: Int) -> String? {
        total > 1 ? "Voice \(min(done + 1, total)) of \(total)" : nil
    }

    /// The note under Who spoke.
    static func whoNote(unnamed: Int, linkedTitle: String?) -> String {
        if unnamed == 1 { return "1 voice needs a name. Tap it, hear a line, and say who it is." }
        if unnamed > 1 { return "\(unnamed) voices need names. Tap one to start." }
        if let linkedTitle { return "From \u{201C}\(linkedTitle)\u{201D}. Tap a name to change it." }
        return "Tap a name to change it. Link the meeting to an event to fill these from the invite."
    }

    /// "Hear a line · 0:08".
    static func sampleLabel(seconds: Double, playing: Bool) -> String {
        if playing { return "Playing" }
        let s = max(1, Int(seconds.rounded()))
        return "Hear a line \u{00B7} \(s / 60):" + String(format: "%02d", s % 60)
    }

    static func rememberNote(on: Bool) -> String {
        on ? "Next time Skjald offers this name when it hears the voice. The voice print stays on this phone."
           : "The name applies to this meeting only."
    }

    static func namedConfirmation(_ name: String, remembered: Bool) -> String {
        remembered ? "\(name) is named here and in every meeting this voice is in." : "\(name) is named in this meeting only."
    }

    static func mergedConfirmation(_ name: String) -> String { "Merged into \(name). Every line moved over." }

    /// "Outcome 1/3" once something is ticked.
    static func outcomeTabLabel(ticked: Int, total: Int) -> String {
        ticked > 0 && total > 0 ? "Outcome \(ticked)/\(total)" : "Outcome"
    }

    /// "Written with your note. See them" (only the notes taken during the meeting were read when it was written).
    static func notesLine(count: Int) -> String? {
        guard count > 0 else { return nil }
        return "Written with " + (count == 1 ? "your note" : "your \(count) notes") + ". See them"
    }
}
