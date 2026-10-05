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
