// Plain-Swift checks of the native reminder planner (a port of planReminders in
// frontend/src/lib/calendarReminders.ts), run on the Mac with scripts/test-system-reminders.sh.
// SystemReminderPlanner.swift has no UserNotifications / EventKit / UI dependency. The expected ids
// are the ones the web app's tests pin, so the same meeting gets the same notification id.

import Foundation

var failures = 0
func check(_ condition: @autoclosure () -> Bool, _ message: String, line: Int = #line) {
    if !condition() { failures += 1; print("FAIL (line \(line)): \(message)") }
}

func date(_ iso: String) -> Date { ISO8601DateFormatter().date(from: iso)! }
func event(_ summary: String, _ iso: String, link: String? = nil) -> SystemReminderEvent {
    SystemReminderEvent(summary: summary, start: date(iso), meetingLink: link)
}

let now = date("2026-10-01T08:00:00Z")

// Ids and copy pinned to what the TypeScript produces for the same inputs.
let plan = SystemReminderPlanner.plan(
    events: [event("Standup", "2026-10-01T09:00:00Z"), event("Kunde", "2026-10-01T09:30:00Z", link: "https://zoom.us/j/1")],
    leadMinutes: 5, now: now)
check(plan.map(\.id) == [1001372701, 893028817], "ids match the TypeScript: \(plan.map(\.id))")
check(plan[0].identifier == "1001372701", "identifier is the bare id")
check(plan[0].title == "Standup starts in 5 minutes", "title")
check(plan[0].body == "No link on the invite, so record the room from here.", "room body")
check(plan[0].category == "meeting-reminder-room", "room category")
check(plan[1].body == "Zoom call. Skjald records the room, not the call audio.", "call body")
check(plan[1].category == "meeting-reminder-call", "call category")
check(plan[0].fireAt == date("2026-10-01T08:55:00Z"), "fires lead minutes before")

// Lead choice from Settings.
check(SystemReminderPlanner.leadMinutes("off") == nil, "off")
check(SystemReminderPlanner.leadMinutes("5") == 5 && SystemReminderPlanner.leadMinutes("10") == 10 && SystemReminderPlanner.leadMinutes("15") == 15, "5/10/15")
check(SystemReminderPlanner.leadMinutes("7") == nil && SystemReminderPlanner.leadMinutes("") == nil, "anything else is off")

// Titles and platform labels.
check(SystemReminderPlanner.title("A", minutesBefore: 1) == "A starts in 1 minute", "singular")
check(SystemReminderPlanner.title("A", minutesBefore: 0) == "A starts now", "now")
check(SystemReminderPlanner.platformLabel("https://meet.google.com/x") == "Google Meet", "meet")
check(SystemReminderPlanner.platformLabel("https://teams.live.com/x") == "Microsoft Teams", "teams")
check(SystemReminderPlanner.platformLabel("https://x.webex.com/x") == "Video call", "webex falls back, as in the web app")

// Past / within the 10 s buffer / beyond 48 h are skipped; sub-second starts truncate.
let skip = SystemReminderPlanner.plan(
    events: [
        event("past", "2026-10-01T08:04:00Z"), event("buffer", "2026-10-01T08:05:10Z"), event("ok", "2026-10-01T08:05:11Z"),
        event("far", "2026-10-03T08:05:01Z"), event("edge", "2026-10-03T08:05:00Z"),
    ], leadMinutes: 5, now: now)
check(skip.map(\.title) == ["ok starts in 5 minutes", "edge starts in 5 minutes"], "skips: \(skip.map(\.title))")
let fractional = Date(timeIntervalSince1970: date("2026-10-01T09:00:00Z").timeIntervalSince1970 + 0.9)
check(SystemReminderPlanner.plan(events: [SystemReminderEvent(summary: "s", start: fractional, meetingLink: nil)], leadMinutes: 5, now: now)[0].id == plan[0].id,
      "fractional seconds truncate")

// Dedupe by id, soonest first, cap of 60.
let dup = SystemReminderPlanner.plan(
    events: [event("b", "2026-10-01T10:00:00Z"), event("a", "2026-10-01T09:00:00Z"), event("a again", "2026-10-01T09:00:00Z")],
    leadMinutes: 5, now: now)
check(dup.map(\.title) == ["a starts in 5 minutes", "b starts in 5 minutes"], "dedupe + sort")
let many = (0..<80).map { event("e\($0)", "2026-10-01T09:00:00Z").withStart(date("2026-10-01T09:00:00Z").addingTimeInterval(Double($0) * 60)) }
let capped = SystemReminderPlanner.plan(events: many, leadMinutes: 5, now: now)
check(capped.count == 60 && capped[0].title.hasPrefix("e0 "), "cap of 60 keeps the soonest")
check(SystemReminderPlanner.plan(events: many, leadMinutes: 5, now: now, cap: 3).count == 3, "custom cap")

// Sync: only integer identifiers (ours) are ever cancelled.
func r(_ id: Int) -> SystemPlannedReminder {
    SystemPlannedReminder(id: id, fireAt: now.addingTimeInterval(600), title: "", body: "", category: "", meetingLink: nil, extra: [:])
}
let d = SystemReminderSync.diff(desired: [r(1), r(2)], pendingIds: ["1", "3", "outcome-m1", "paused-call"])
check(d.toAdd.map(\.id) == [2], "adds only what is missing")
check(d.toCancel == ["3"], "cancels only own stale ones: \(d.toCancel)")
let off = SystemReminderSync.diff(desired: [], pendingIds: ["3", "outcome-m1"])
check(off.toCancel == ["3"] && off.toAdd.isEmpty, "reminders off cancels ours, leaves the others")

// The notification's extra data.
let withEvent = SystemReminderPlanner.plan(
    events: [SystemReminderEvent(summary: "Standup", start: date("2026-10-01T09:00:00Z"), meetingLink: "https://zoom.us/j/1",
                                 id: "ek-1", source: "apple", attendees: ["Mette", "  Jonas  ", "   ", "Søren/Ø"])],
    leadMinutes: 5, now: now)
let extra = withEvent[0].extra
check(extra["meetingLink"] == "https://zoom.us/j/1", "extra keeps meetingLink")
check(extra["eventId"] == "ek-1" && extra["source"] == "apple", "extra carries the event id and source")
check(extra["title"] == "Standup", "extra title is the event's")
check(extra["start"] == "2026-10-01T09:00:00Z", "extra start is ISO, whole seconds: \(extra["start"] ?? "nil")")
check(extra["attendees"] == #"["Mette","Jonas","Søren/Ø"]"#, "attendees are a JSON array, blanks dropped: \(extra["attendees"] ?? "nil")")
check(Set(extra.keys) == ["meetingLink", "eventId", "source", "title", "start", "attendees"], "no other keys")
let anon = SystemReminderPlanner.plan(events: [event("Walk", "2026-10-01T09:00:00Z")], leadMinutes: 5, now: now)[0].extra
check(anon["eventId"] == nil && anon["source"] == nil && anon["meetingLink"] == "" && anon["title"] == "Walk" && anon["attendees"] == "[]", "extra without identity")
check(SystemReminderExtra.build(meetingLink: nil, id: "x", source: "notion", title: "t", start: now, attendees: [])["eventId"] == nil, "unknown source")
let longNames = (0..<12).map { "n\($0)" + String(repeating: "x", count: 60) }
let capped8 = SystemReminderExtra.capAttendees(longNames)
check(capped8.count == 8 && capped8.allSatisfy { $0.unicodeScalars.count <= 40 }, "attendee caps")
check(SystemReminderExtra.build(meetingLink: nil, id: nil, source: nil, title: String(repeating: "t", count: 500), start: now, attendees: [])["title"]?.count == 120, "title cap")

// Parsing what a tapped reminder carries.
let target = SystemReminderExtra.parse(extra)
check(target?.title == "Standup" && target?.eventId == "ek-1" && target?.source == "apple", "parse: identity")
check(target?.attendees == ["Mette", "Jonas", "Søren/Ø"] && target?.meetingLink == "https://zoom.us/j/1", "parse: attendees and link")
check(SystemReminderExtra.parse(["kind": "outcome_ready"]) == nil, "an unrelated notification has no target")
check(SystemReminderExtra.parse(["title": "T", "eventId": "x", "source": "notion"])?.eventId == nil, "parse: unknown source is not linked")
check(SystemReminderExtra.parse(["title": "T", "attendees": "not json"])?.attendees == [], "parse: bad attendees")

// Outcome-ready and other notification copy (matches notifications/outcome_ready.rs tests).
check(SystemOutcomeCopy.compose(title: "Friday ship", decisions: 3, actions: 2).body == "Three decisions, two to-dos.", "counts line")
check(SystemOutcomeCopy.compose(title: "Friday ship", decisions: 3, actions: 2).title == "Friday ship is written up", "outcome title")
let hidden = SystemOutcomeCopy.compose(title: "Case review Hansen", decisions: 3, actions: 2, sensitive: true)
check(hidden.title == "A sensitive meeting is written up" && hidden.body == "Open it to read it.", "a sensitive outcome names no title and no counts")
check(!hidden.title.contains("Hansen"), "the title is not in the notification")
check(SystemOutcomeCopy.countsLine(decisions: 0, actions: 2) == "Two to-dos.", "only actions")
check(SystemOutcomeCopy.countsLine(decisions: 1, actions: 0) == "One decision.", "singular decision")
check(SystemOutcomeCopy.countsLine(decisions: 14, actions: 1) == "14 decisions, one to-do.", "digits past twelve")
check(SystemOutcomeCopy.compose(title: "X", decisions: 0, actions: 0).body == "Open it to read it.", "nothing to count")
check(SystemOutcomeCopy.importFinished(title: "  ").title == "Your import is imported", "import without a title")
check(SystemOutcomeCopy.importFinished(title: "Call").body == "The transcript is ready to read.", "import body")

extension SystemReminderEvent {
    func withStart(_ start: Date) -> SystemReminderEvent { var copy = self; copy.start = start; return copy }
}

if failures > 0 { print("\(failures) failure(s)"); exit(1) }
print("system reminders: all checks passed")
