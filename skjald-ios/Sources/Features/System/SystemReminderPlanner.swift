import Foundation

// Pure logic for the meeting reminders: which local notifications should be pending, with what
// copy, and what has to be added or cancelled to get there. No UserNotifications, EventKit or UI,
// so scripts/test-system-reminders.sh compiles and runs it on the Mac.
//
// A port of `planReminders`, `reminderId`, `meetingReminderContent` (frontend/src/lib/calendarReminders.ts)
// and `buildReminderExtra` (lib/reminderRecordTarget.ts). Ids, copy, horizon and cap are identical
// to the web app's, so the same meeting gets the same notification id on both.

/// A calendar event as the planner needs it.
struct SystemReminderEvent: Equatable {
    var summary: String
    var start: Date
    /// nil for events with no video link on the invite: the "record the room" case.
    var meetingLink: String?
    /// The provider's event id and the source it belongs to ("apple"); what Record links to.
    var id: String?
    var source: String?
    /// The other attendees' names (the person themself is not in it).
    var attendees: [String] = []
}

/// The notification's extra data. Every value is a string (the notification's `userInfo` stays
/// small); `attendees` is a JSON-encoded array.
enum SystemReminderExtra {
    static let maxAttendees = 8
    static let nameMax = 40
    static let titleMax = 120
    static let sources: Set<String> = ["apple", "google", "microsoft"]

    /// Cuts to `max` unicode scalars.
    static func clip(_ text: String, _ max: Int) -> String {
        let scalars = text.unicodeScalars
        return scalars.count <= max ? text : String(String.UnicodeScalarView(scalars.prefix(max)))
    }

    static func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    static func capAttendees(_ names: [String]) -> [String] {
        var kept: [String] = []
        for raw in names {
            let name = trimmed(clip(trimmed(raw), nameMax))
            if name.isEmpty { continue }
            kept.append(name)
            if kept.count >= maxAttendees { break }
        }
        return kept
    }

    /// ISO 8601 UTC with whole seconds ("2026-10-01T09:00:00Z").
    static func isoWholeSeconds(_ date: Date) -> String {
        ISO8601DateFormatter().string(from: Date(timeIntervalSince1970: date.timeIntervalSince1970.rounded(.down)))
    }

    static func build(meetingLink: String?, id: String?, source: String?, title: String, start: Date, attendees: [String]) -> [String: String] {
        var extra: [String: String] = ["meetingLink": meetingLink ?? ""]
        let eventId = trimmed(id ?? "")
        if !eventId.isEmpty, let source, sources.contains(source) {
            extra["eventId"] = eventId
            extra["source"] = source
        }
        extra["title"] = clip(trimmed(title), titleMax)
        extra["start"] = isoWholeSeconds(start)
        let data = (try? JSONSerialization.data(withJSONObject: capAttendees(attendees), options: [.withoutEscapingSlashes])) ?? Data("[]".utf8)
        extra["attendees"] = String(data: data, encoding: .utf8) ?? "[]"
        return extra
    }

    /// What a tapped reminder carries, or nil for one without a title (an unrelated notification).
    struct Target: Equatable {
        var title: String
        var eventId: String?
        var source: String?
        var start: String
        var attendees: [String]
        var meetingLink: String?
    }

    static func parse(_ extra: [String: Any]) -> Target? {
        let title = trimmed(extra["title"] as? String ?? "")
        if title.isEmpty { return nil }
        let id = trimmed(extra["eventId"] as? String ?? "")
        let source = extra["source"] as? String
        let known = !id.isEmpty && source.map { sources.contains($0) } == true
        var attendees: [String] = []
        if let raw = extra["attendees"] as? String, let data = raw.data(using: .utf8),
           let parsed = (try? JSONSerialization.jsonObject(with: data)) as? [Any] {
            attendees = capAttendees(parsed.compactMap { $0 as? String })
        }
        let link = trimmed(extra["meetingLink"] as? String ?? "")
        return Target(title: title, eventId: known ? id : nil, source: known ? source : nil,
                      start: extra["start"] as? String ?? "", attendees: attendees, meetingLink: link.isEmpty ? nil : link)
    }
}

struct SystemPlannedReminder: Equatable {
    let id: Int
    var identifier: String { String(id) }
    let fireAt: Date
    let title: String
    let body: String
    let category: String
    let meetingLink: String?
    let extra: [String: String]
}

enum SystemReminderPlanner {
    /// Same constants as the web app.
    static let horizon: TimeInterval = 48 * 60 * 60
    static let maxScheduled = 60
    static let pastBuffer: TimeInterval = 10
    /// How many events (soonest first) are considered.
    static let fetchLimit = 20

    static let categoryCall = "meeting-reminder-call"
    static let categoryRoom = "meeting-reminder-room"
    static let actionRecord = "record"
    static let actionDismiss = "dismiss"
    static let bodyCall = "{platform} call. Skjald records the room, not the call audio."
    static let bodyRoom = "No link on the invite, so record the room from here."

    /// The lead time chosen in Settings ("off" | "5" | "10" | "15"), or nil when reminders are off.
    static func leadMinutes(_ choice: String) -> Int? {
        guard let n = Int(choice), [5, 10, 15].contains(n) else { return nil }
        return n
    }

    /// A deterministic 31-bit id from (event start in whole seconds, lead): FNV-1a over the UTF-16
    /// units of "<seconds>:<lead>", exactly like `reminderId` (`Math.imul`, then `>>> 1`).
    static func reminderId(startSeconds: Int64, minutesBefore: Int) -> Int {
        var hash: UInt32 = 0x811c9dc5
        for unit in "\(startSeconds):\(minutesBefore)".utf16 {
            hash ^= UInt32(unit)
            hash = hash &* 0x01000193
        }
        return Int(hash >> 1)
    }

    static func wholeSeconds(_ date: Date) -> Int64 { Int64(date.timeIntervalSince1970.rounded(.down)) }

    static func platformLabel(_ link: String) -> String {
        if link.contains("zoom.us") { return "Zoom" }
        if link.contains("meet.google.com") { return "Google Meet" }
        if link.contains("teams.microsoft.com") || link.contains("teams.live.com") { return "Microsoft Teams" }
        return "Video call"
    }

    /// "Standup starts in 5 minutes" / "... 1 minute" / "Standup starts now".
    static func title(_ summary: String, minutesBefore: Int) -> String {
        if minutesBefore == 0 { return "\(summary) starts now" }
        return "\(summary) starts in \(minutesBefore) minute\(minutesBefore == 1 ? "" : "s")"
    }

    static func content(summary: String, minutesBefore: Int, meetingLink: String?) -> (title: String, body: String, category: String) {
        let title = title(summary, minutesBefore: minutesBefore)
        if let link = meetingLink, !link.isEmpty {
            return (title, bodyCall.replacingOccurrences(of: "{platform}", with: platformLabel(link)), categoryCall)
        }
        return (title, bodyRoom, categoryRoom)
    }

    /// One reminder per event at the lead time, for events starting within the horizon, soonest
    /// first, capped. An empty-string link counts as no link.
    static func plan(
        events: [SystemReminderEvent], leadMinutes: Int, now: Date,
        horizon: TimeInterval = SystemReminderPlanner.horizon, cap: Int = SystemReminderPlanner.maxScheduled
    ) -> [SystemPlannedReminder] {
        var planned: [SystemPlannedReminder] = []
        var seen = Set<Int>()
        for event in events {
            let startSeconds = wholeSeconds(event.start)
            let fireAt = Date(timeIntervalSince1970: Double(startSeconds) - Double(leadMinutes) * 60)
            if fireAt.timeIntervalSince(now) <= pastBuffer { continue }
            if fireAt.timeIntervalSince(now) > horizon { continue }
            let id = reminderId(startSeconds: startSeconds, minutesBefore: leadMinutes)
            if seen.contains(id) { continue }
            seen.insert(id)
            let c = content(summary: event.summary, minutesBefore: leadMinutes, meetingLink: event.meetingLink)
            let extra = SystemReminderExtra.build(
                meetingLink: event.meetingLink, id: event.id, source: event.source, title: event.summary,
                start: Date(timeIntervalSince1970: Double(startSeconds)), attendees: event.attendees)
            planned.append(SystemPlannedReminder(id: id, fireAt: fireAt, title: c.title, body: c.body, category: c.category,
                                                 meetingLink: event.meetingLink, extra: extra))
        }
        // Stable: ties keep input order.
        let sorted = planned.enumerated().sorted {
            $0.element.fireAt != $1.element.fireAt ? $0.element.fireAt < $1.element.fireAt : $0.offset < $1.offset
        }.map { $0.element }
        return Array(sorted.prefix(cap))
    }
}

/// What to add and cancel so the pending reminders equal the planned ones.
struct SystemReminderDiff: Equatable {
    var toAdd: [SystemPlannedReminder]
    var toCancel: [String]
}

enum SystemReminderSync {
    /// Identifiers of reminders this app owns are plain integers; any other pending notification
    /// (an outcome-ready one, a paused one) is left alone.
    static func owns(_ identifier: String) -> Bool { !identifier.isEmpty && identifier.allSatisfy(\.isNumber) }

    static func diff(desired: [SystemPlannedReminder], pendingIds: Set<String>) -> SystemReminderDiff {
        let desiredIds = Set(desired.map(\.identifier))
        let toCancel = pendingIds.filter { owns($0) && !desiredIds.contains($0) }.sorted()
        let toAdd = desired.filter { !pendingIds.contains($0.identifier) }
        return SystemReminderDiff(toAdd: toAdd, toCancel: toCancel)
    }
}

// MARK: - Other notification copy

/// "Outcome ready" (frontend notifications/outcome_ready.rs `compose_copy`): the counts, spelled
/// out to twelve, only the parts that exist.
enum SystemOutcomeCopy {
    static let openCategory = "outcome-ready-open"
    static let openAction = "open-outcome"

    private static let words = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"]

    static func spell(_ n: Int) -> String { n < words.count ? words[n] : String(n) }

    /// "Three decisions, two to-dos." / "" when there is nothing to count.
    static func countsLine(decisions: Int, actions: Int) -> String {
        func plural(_ n: Int, _ one: String, _ many: String) -> String { "\(spell(n)) \(n == 1 ? one : many)" }
        var parts: [String] = []
        if decisions > 0 { parts.append(plural(decisions, "decision", "decisions")) }
        if actions > 0 { parts.append(plural(actions, "to-do", "to-dos")) }
        guard !parts.isEmpty else { return "" }
        let line = parts.joined(separator: ", ")
        return line.prefix(1).uppercased() + line.dropFirst() + "."
    }

    /// A sensitive meeting (Professional use) is named by neither its title nor its counts: "A sensitive meeting is written up".
    static func compose(title: String, decisions: Int, actions: Int, sensitive: Bool = false) -> (title: String, body: String) {
        if sensitive { return ("A sensitive meeting is written up", "Open it to read it.") }
        let counts = countsLine(decisions: decisions, actions: actions)
        return ("\(title) is written up", counts.isEmpty ? "Open it to read it." : counts)
    }

    static func importFinished(title: String) -> (title: String, body: String) {
        let t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        return ("\(t.isEmpty ? "Your import" : t) is imported", "The transcript is ready to read.")
    }

    static let pausedByCallTitle = "Recording paused by a call"
    static let pausedByCallBody = "Open Skjald to resume it."
}
