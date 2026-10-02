import Foundation

/// One entry per meeting, across Apple Calendar, Google and Outlook. Apple Calendar often shows the
/// same Google or Outlook events that Skjald's own connections return, so without this Home and the
/// reminders would list a meeting twice.
///
/// A literal port of `mergeDuplicateEvents` in `frontend/src/services/calendarEvents.ts` (the Rust
/// twin is `skjald_core::calendar::merge`, which joins Google and Outlook inside the core). Foundation
/// only, so `scripts/test-event-merger.sh` checks it on the Mac without the app or the core.
enum EventMerger {
    /// The same meeting seen through two sources: same title (case and spacing ignored), starting in
    /// the same minute.
    static func sameMeetingKey(_ event: UpcomingEvent) -> String {
        let minute = Int((event.start.timeIntervalSince1970 / 60).rounded(.down))
        let title = event.title.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ").lowercased()
        return "\(title)|\(minute)"
    }

    /// The earliest event wins a duplicate (callers pass Apple first); what it lacks (a link, a place,
    /// attendees) is filled in from the copies. The winner keeps its own id and source; the others'
    /// ids are kept beside it in `alsoIds`. Order of first appearance is kept.
    static func merge(_ events: [UpcomingEvent]) -> [UpcomingEvent] {
        var order: [String] = []
        var byMeeting: [String: UpcomingEvent] = [:]
        for var event in events {
            if event.sources.isEmpty { event.sources = [event.source] }
            let key = sameMeetingKey(event)
            guard var kept = byMeeting[key] else {
                order.append(key)
                byMeeting[key] = event
                continue
            }
            for other in [event.id] + event.alsoIds
            where !other.isEmpty && other != kept.id && !kept.alsoIds.contains(other) {
                kept.alsoIds.append(other)
            }
            for source in event.sources where !kept.sources.contains(source) { kept.sources.append(source) }
            if kept.calendarLink == nil { kept.calendarLink = event.calendarLink }
            if kept.meetingLink == nil { kept.meetingLink = event.meetingLink }
            if kept.location == nil { kept.location = event.location }
            if kept.end == nil { kept.end = event.end }
            var known = Set(kept.attendees.map { $0.lowercased() })
            for name in event.attendees where known.insert(name.lowercased()).inserted { kept.attendees.append(name) }
            byMeeting[key] = kept
        }
        return order.compactMap { byMeeting[$0] }
    }

    /// Merged, soonest first, with the row keys Home needs (`<start ms>-<index>`, unique per list).
    /// The sort is stable, so two events starting together keep their source order.
    static func combine(_ lists: [[UpcomingEvent]], limit: Int) -> [UpcomingEvent] {
        let merged = merge(lists.flatMap { $0 })
            .enumerated()
            .sorted { a, b in a.element.start == b.element.start ? a.offset < b.offset : a.element.start < b.element.start }
            .map(\.element)
        return merged.prefix(max(0, limit)).enumerated().map { index, event in
            var e = event
            e.key = "\(Int(event.start.timeIntervalSince1970 * 1000))-\(index)"
            return e
        }
    }
}
