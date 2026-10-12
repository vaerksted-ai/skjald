import Foundation

/// What Home hands to the screens it opens, without adding Router cases (the web does the same with
/// `nextRecordingTarget`, a module-level cell, and URL query parameters).

/// The meeting a Record tap is for (`lib/reminderRecordTarget.ts`, `targetFromEvent`). The Record
/// pill on a calendar event sets it before pushing `Route.recording`; the recording screen takes it
/// once (`take()`): the title from the event, the calendar link and the attendees (which seed the
/// consent list).
struct RecordingTarget: Equatable {
    var title: String
    var eventId: String?
    var source: String?
    /// RFC3339.
    var start: String?
    var attendees: [String] = []
    var meetingLink: String?
}

@MainActor
final class NextRecordingTarget {
    static let shared = NextRecordingTarget()
    private var target: RecordingTarget?

    func set(_ target: RecordingTarget?) {
        self.target = target
        // The recording screen takes it from its own holder (with a two-minute lifetime).
        RecordingStartTarget.set(target)
    }
    /// Returns the pending target once and clears it.
    func take() -> RecordingTarget? {
        defer { target = nil }
        return target
    }
}

/// Where to land inside a session when it opens from a search result: the Transcript tab, scrolled
/// to the matching line (the web pushes `/meeting-details?id=..&tab=transcript&line=..`). The
/// session screen takes it once on appear.
struct SessionFocus: Equatable {
    var sessionId: String
    var tab: String
    var lineId: String
}

@MainActor
final class NextSessionFocus {
    static let shared = NextSessionFocus()
    private var focus: SessionFocus?

    func set(_ focus: SessionFocus?) { self.focus = focus }
    /// Returns the pending focus for `sessionId` once and clears it.
    func take(for sessionId: String) -> SessionFocus? {
        defer { focus = nil }
        guard let focus, focus.sessionId == sessionId else { return nil }
        return focus
    }
}
