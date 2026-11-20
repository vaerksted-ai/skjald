import Foundation

// The Apple Watch's pure phone-side rules, with no UIKit, WatchConnectivity or Rust in them, so they run
// on the Mac (scripts/test-watch-phone-logic.sh). Ported from frontend/src/lib/watch.ts and the checks
// in tauri-plugin-watch-capture's WatchCapturePlugin.swift.

/// Keys of the metadata the watch attaches to each transferred file, of the acknowledgement sent
/// back, and of the application context and messages. The watch target (`Watch/Wire.swift`) has its
/// own copy of these strings: the two sides share a wire format, not code.
enum WatchPhoneWire {
    static let id = "id"
    static let startedAtMs = "startedAtMs"
    static let durationSeconds = "durationSeconds"
    static let markersSeconds = "markersSeconds"
    static let chunkIndex = "chunkIndex"
    static let chunkCount = "chunkCount"
    /// The positions of the chunks a recording is made of (a chunk may be missing from the middle: it was unreadable).
    static let chunkIndices = "chunkIndices"
    static let consentRequestId = "consentRequestId"
    static let announcedAtMs = "announcedAtMs"
    static let announceLine = "announceLine"
    /// `transferUserInfo` payload the phone sends once a recording is imported.
    static let acknowledged = "acknowledged"
    /// `transferUserInfo` payload once its write-up is finished (value: the watch recording id).
    static let outcomeReady = "outcomeReady"
    static let meetingId = "meetingId"
    static let title = "title"

    // Application context, phone -> watch.
    static let ctxAnnounce = "announce"
    static let ctxStrict = "strict"
    static let ctxAnnounceLine = "announceLine"
    static let ctxShowReminders = "showReminders"
    static let ctxUploadFromWatch = "uploadFromWatch"
    static let ctxProcessOn = "processOn"
    static let ctxNextTitle = "nextTitle"
    static let ctxNextStartMs = "nextStartMs"
    static let ctxNextPlace = "nextPlace"
    /// Bool: the phone's meeting gate is open (`MeetingAllowance`). The watch does not start a take while it is false.
    static let ctxMeetingsOpen = "meetingsOpen"
    static let ctxConsent = "consent"

    // Messages, watch -> phone (`kind`), and the progress message back.
    static let kind = "kind"
    /// Watch -> phone (`transferUserInfo`): the recording has stopped; says which chunks make it up.
    static let kindRecordingFinished = "recording_finished"
    static let kindConsentRequest = "consent_request"
    static let kindConsentCancel = "consent_cancel"
    static let kindConsentProgress = "consent_progress"
    static let kindOpenSession = "open_session"
    static let requestId = "requestId"
    static let agreed = "agreed"
    static let total = "total"
    // Application context, watch -> phone.
    static let queueCount = "queueCount"
    static let queueBytes = "queueBytes"

    /// The Handoff activity the watch's "Open on iPhone" offers.
    static let openSessionActivity = "skjald.vaerksted.ai.open-session"
}

enum WatchRules {
    /// Ids become file names, so anything but a plain token is refused.
    static func isSafeID(_ id: String) -> Bool {
        !id.isEmpty && id.count <= 64
            && id.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || $0 == "-" }
    }

    /// A chunk's position is one this phone will keep. Chunks are sent while the recording is still going,
    /// so how many there will be is not known yet.
    static func isValidChunkIndex(_ index: Int) -> Bool { index >= 0 && index < 2000 }

    /// Chunk file name, sorted lexically when joined: `chunk-00007.m4a`.
    static func chunkFileName(index: Int, pathExtension: String) -> String {
        String(format: "chunk-%05d.%@", index, pathExtension.isEmpty ? "m4a" : pathExtension)
    }

    /// The position in `chunk-00007.m4a`, or nil for any other name.
    static func chunkIndex(ofFileName name: String) -> Int? {
        guard name.hasPrefix("chunk-") else { return nil }
        let digits = name.dropFirst("chunk-".count).prefix { $0.isNumber }
        return digits.isEmpty ? nil : Int(digits)
    }

    /// The chunks a finished recording is made of: the watch's list, or (older watch builds) 0 up to the count.
    /// Nil until the watch has said the recording stopped.
    static func expectedIndices(list: [Int]?, count: Int?) -> [Int]? {
        if let list, !list.isEmpty, list.allSatisfy(isValidChunkIndex) { return Array(Set(list)).sorted() }
        if let count, count > 0, count <= 2000 { return Array(0..<count) }
        return nil
    }

    /// The recording has stopped and every chunk it is made of has arrived.
    static func isComplete(chunkNames: [String], indices: [Int]?) -> Bool {
        guard let indices, !indices.isEmpty else { return false }
        let have = Set(chunkNames.compactMap(chunkIndex(ofFileName:)))
        return indices.allSatisfy(have.contains)
    }

    /// The chunks in the order they are joined (only the ones the recording is made of).
    static func joinOrder(_ names: [String], indices: [Int]) -> [String] {
        let wanted = Set(indices)
        return names
            .filter { chunkIndex(ofFileName: $0).map(wanted.contains) ?? false }
            .sorted { (chunkIndex(ofFileName: $0) ?? 0) < (chunkIndex(ofFileName: $1) ?? 0) }
    }

    /// The ids found in an inbox listing that are not yet acknowledged (`.done`): whole (`.m4a`) or in pieces.
    static func pendingIDs(inbox names: [String]) -> [String] {
        let done = Set(names.filter { $0.hasSuffix(".done") }.map { String($0.dropLast(".done".count)) })
        var ids = Set<String>()
        for name in names {
            if name.hasSuffix(".chunks") { ids.insert(String(name.dropLast(".chunks".count))) }
            else if name.hasSuffix(".m4a") { ids.insert(String(name.dropLast(".m4a".count))) }
        }
        return ids.filter { isSafeID($0) && !done.contains($0) }.sorted()
    }

    // MARK: Settings > Apple Watch (lib/watch.ts)

    /// What `WCSession` says, plus the queue the watch last reported and what waits here.
    struct Status: Equatable {
        var supported = false
        var paired = false
        var installed = false
        var reachable = false
        var queueCount = 0
        var queueBytes = 0

        static let none = Status()

        /// The Apple Watch row is shown only when a watch is paired (design: "shown only when paired").
        var visible: Bool { supported && paired }
    }

    private static func megabytes(_ bytes: Int) -> String { String(format: "%.1f MB", Double(bytes) / 1_048_576) }

    /// "Paired" / "Not installed" / "Not paired": the Status row's value.
    static func statusValue(_ s: Status) -> String {
        if !s.paired { return "Not paired" }
        return s.installed ? "Paired" : "Not installed"
    }

    /// The Status row's description; nil when there is nothing to add.
    static func statusDetail(_ s: Status) -> String? {
        if !s.paired { return nil }
        if !s.installed { return "Open the Watch app on this phone and install Skjald." }
        var parts = [s.reachable ? "In range." : "Not in range. Recordings wait on the watch."]
        if s.queueCount > 0 {
            let n = s.queueCount
            let size = s.queueBytes > 0 ? ", \(megabytes(s.queueBytes))" : ""
            parts.append("\(n) \(n == 1 ? "recording" : "recordings") waiting\(size).")
        }
        return parts.joined(separator: " ")
    }

    /// The note under "Upload from the watch". The switch only matters once write-ups are in Skjald Cloud
    /// (`processOn` is the core's *effective* mode: "device" or "cloud"), so while they are on the phone the note
    /// says where recordings go instead; with the switch off, or with Cloud, there is nothing to add.
    static func uploadNote(uploadFromWatch: Bool, processOn: String?) -> String? {
        guard uploadFromWatch, processOn != "cloud" else { return nil }
        return "Recordings go to this phone. Upload from the watch applies when write-ups are in Skjald Cloud."
    }

    /// The page's closing note: the watch only records.
    static let footer = "The watch only records. Transcription and the write-up happen on this phone, or in Skjald Cloud when you choose it. For the Action button, choose Skjald under Action Button in the Watch app on this phone (Apple Watch Ultra)."

    // MARK: The participant card the watch asks for

    struct Person: Equatable { var name: String; var agreed: Bool }

    /// "2 of 3 agreed" as numbers; nil when nobody is on the card, which the watch never starts on.
    static func tally(_ people: [Person]) -> (agreed: Int, total: Int)? {
        people.isEmpty ? nil : (people.filter(\.agreed).count, people.count)
    }

    static func everyoneAgreed(_ people: [Person]) -> Bool {
        guard let t = tally(people) else { return false }
        return t.agreed == t.total
    }
}
