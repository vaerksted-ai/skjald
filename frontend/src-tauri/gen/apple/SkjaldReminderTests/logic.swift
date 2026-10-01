// Plain-Swift checks of the background reminder planner (a port of planReminders in
// frontend/src/lib/calendarReminders.ts), run on the Mac:
//   frontend/scripts/test-reminder-planner.sh
// ReminderPlanner.swift has no Tauri / EventKit / UserNotifications dependency.

import Foundation

var failures = 0
func check(_ condition: @autoclosure () -> Bool, _ message: String, line: Int = #line) {
  if !condition() { failures += 1; print("FAIL (line \(line)): \(message)") }
}

func date(_ iso: String) -> Date { ISO8601DateFormatter().date(from: iso)! }

@main
struct Main {
  static func main() {
    let now = date("2026-10-01T08:00:00Z")
    let config = ReminderConfig()

    // Ids and copy pinned to what the TypeScript produces for the same inputs
    // (tests/lib/reminderStore.test.ts has the same numbers).
    let plan = ReminderPlanner.plan(
      events: [
        ReminderEvent(summary: "Standup", start: date("2026-10-01T09:00:00Z"), meetingLink: nil),
        ReminderEvent(summary: "Kunde", start: date("2026-10-01T09:30:00Z"), meetingLink: "https://zoom.us/j/1"),
      ], leadMinutes: 5, now: now, config: config)
    check(plan.map { $0.id } == [1001372701, 893028817], "ids match the TypeScript: \(plan.map { $0.id })")
    check(plan[0].identifier == "1001372701", "identifier is the bare id, as the notification plugin sets it")
    check(plan[0].title == "Standup starts in 5 minutes", "title")
    check(plan[0].body == "No link on the invite, so record the room from here.", "room body")
    check(plan[0].category == "meeting-reminder-room", "room category")
    check(plan[1].body == "Zoom call. Skjald records the room, not the call audio.", "call body")
    check(plan[1].category == "meeting-reminder-call", "call category")
    check(plan[0].fireAt == date("2026-10-01T08:55:00Z"), "fires lead minutes before")

    // Titles: singular, now.
    check(ReminderPlanner.title("A", minutesBefore: 1, config: config) == "A starts in 1 minute", "singular")
    check(ReminderPlanner.title("A", minutesBefore: 0, config: config) == "A starts now", "now")
    // Platform labels.
    check(ReminderPlanner.platformLabel("https://meet.google.com/x") == "Google Meet", "meet")
    check(ReminderPlanner.platformLabel("https://teams.live.com/x") == "Microsoft Teams", "teams")
    check(ReminderPlanner.platformLabel("https://x.webex.com/x") == "Video call", "webex falls back, as in TS")
    // Templates from the webview win over the defaults.
    var custom = ReminderConfig()
    custom.titleMany = "{title} in {n}"
    custom.categoryRoom = "r"
    let c = ReminderPlanner.content(summary: "T {n}", minutesBefore: 10, meetingLink: nil, config: custom)
    check(c.title == "T {n} in 10", "template applied: \(c.title)")
    check(c.category == "r", "category from the store")

    // Past / within the 10 s buffer / beyond 48 h are skipped; sub-second starts truncate like ISO.
    let skip = ReminderPlanner.plan(
      events: [
        ReminderEvent(summary: "past", start: date("2026-10-01T08:04:00Z"), meetingLink: nil),
        ReminderEvent(summary: "buffer", start: date("2026-10-01T08:05:10Z"), meetingLink: nil),
        ReminderEvent(summary: "ok", start: date("2026-10-01T08:05:11Z"), meetingLink: nil),
        ReminderEvent(summary: "far", start: date("2026-10-03T08:05:01Z"), meetingLink: nil),
        ReminderEvent(summary: "edge", start: date("2026-10-03T08:05:00Z"), meetingLink: nil),
      ], leadMinutes: 5, now: now, config: config)
    check(skip.map { $0.title } == ["ok starts in 5 minutes", "edge starts in 5 minutes"], "skips: \(skip.map { $0.title })")
    let fractional = Date(timeIntervalSince1970: date("2026-10-01T09:00:00Z").timeIntervalSince1970 + 0.9)
    check(
      ReminderPlanner.plan(events: [ReminderEvent(summary: "s", start: fractional, meetingLink: nil)], leadMinutes: 5, now: now, config: config)[0].id
        == plan[0].id, "fractional seconds truncate")

    // Dedupe by id, soonest first, cap.
    let dup = ReminderPlanner.plan(
      events: [
        ReminderEvent(summary: "b", start: date("2026-10-01T10:00:00Z"), meetingLink: nil),
        ReminderEvent(summary: "a", start: date("2026-10-01T09:00:00Z"), meetingLink: nil),
        ReminderEvent(summary: "a again", start: date("2026-10-01T09:00:00Z"), meetingLink: nil),
      ], leadMinutes: 5, now: now, config: config)
    check(dup.map { $0.title } == ["a starts in 5 minutes", "b starts in 5 minutes"], "dedupe + sort")
    let many = (0..<80).map { ReminderEvent(summary: "e\($0)", start: date("2026-10-01T09:00:00Z").addingTimeInterval(Double($0) * 60), meetingLink: nil) }
    let capped = ReminderPlanner.plan(events: many, leadMinutes: 5, now: now, config: config)
    check(capped.count == 60 && capped[0].title.hasPrefix("e0 "), "cap of 60 keeps the soonest")
    check(ReminderPlanner.plan(events: many, leadMinutes: 5, now: now, config: config, cap: 3).count == 3, "custom cap")

    // Sync: the ownership rules.
    func r(_ id: Int) -> PlannedReminder { PlannedReminder(id: id, fireAt: now.addingTimeInterval(600), title: "", body: "", category: "", meetingLink: nil, extra: [:]) }
    // 1 desired + already pending; 2 desired, missing (add); 3 pending EventKit-sourced, no longer desired (cancel);
    // 4 pending from Google (never cancel); 5 pending, ours from an earlier native run (cancel);
    // 6 pending, unknown to both (leave); 7 in both eventKit and other lists (leave).
    let d = ReminderSync.diff(
      desired: [r(1), r(2)], pendingIds: ["1", "3", "4", "5", "6", "7"],
      owned: ["5", "7"], eventKitIds: ["1", "3"], otherIds: ["4", "7"])
    check(d.toAdd.map { $0.id } == [2], "adds only what is missing")
    check(d.toCancel == ["3", "5"], "cancels only own stale ones: \(d.toCancel)")
    let owned = ReminderSync.nextOwned(owned: ["5", "7", "9"], diff: d, pendingIds: ["1", "3", "4", "5", "6", "7"])
    check(owned == ["7", "2"], "owned after: kept pending ones, minus cancelled, plus added: \(owned)")
    // Reminders off / Apple switched off: nothing desired, own ones cancelled, Google's untouched.
    let off = ReminderSync.diff(desired: [], pendingIds: ["3", "4"], owned: [], eventKitIds: ["3"], otherIds: ["4"])
    check(off.toCancel == ["3"] && off.toAdd.isEmpty, "off cancels only EventKit-sourced")

    // Calendar selection: kind defaults, explicit choices win (mirrors tests/lib/appleCalendars.test.ts).
    let none = CalendarSelection.all
    check(none.isIncluded(id: "x", kind: "caldav") && none.isIncluded(id: "x", kind: "local") && none.isIncluded(id: "x", kind: "exchange"), "work kinds on by default")
    check(!none.isIncluded(id: "x", kind: "subscription") && !none.isIncluded(id: "x", kind: "birthday"), "subscribed and birthday off by default")
    let chosen = CalendarSelection(excluded: ["work", "both"], included: ["holidays", "both"])
    check(!chosen.isIncluded(id: "work", kind: "caldav"), "explicit off wins over the kind")
    check(chosen.isIncluded(id: "holidays", kind: "subscription"), "explicit on wins over the kind")
    check(!chosen.isIncluded(id: "both", kind: "caldav"), "off wins if an id is in both lists")
    check(!chosen.isIncluded(id: "new", kind: "subscription") && chosen.isIncluded(id: "new", kind: "caldav"), "a new calendar follows its kind")
    var cfg = ReminderConfig()
    cfg.excludedCalendarIds = ["a"]
    cfg.includedCalendarIds = ["b"]
    check(CalendarSelection(config: cfg) == CalendarSelection(overrides: ["a": false, "b": true]), "from the store payload")
    check(CalendarSelection(config: ReminderConfig()) == .all, "an older store without the lists selects by kind")

    // The notification's extra data: what Record needs (mirrors tests/lib/reminderRecordTarget.test.ts,
    // which pins the same strings for the same event).
    let withEvent = ReminderPlanner.plan(
      events: [
        ReminderEvent(
          summary: "Standup", start: date("2026-10-01T09:00:00Z"), meetingLink: "https://zoom.us/j/1", id: "ek-1", source: "apple",
          attendees: ["Mette", "  Jonas  ", "   ", "Søren/Ø"])
      ], leadMinutes: 5, now: now, config: config)
    let extra = withEvent[0].extra
    check(extra["meetingLink"] == "https://zoom.us/j/1", "extra keeps meetingLink")
    check(extra["eventId"] == "ek-1" && extra["source"] == "apple", "extra carries the event id and source")
    check(extra["title"] == "Standup", "extra title is the event's, not the notification's")
    check(extra["start"] == "2026-10-01T09:00:00Z", "extra start is ISO, whole seconds: \(extra["start"] ?? "nil")")
    check(extra["attendees"] == #"["Mette","Jonas","Søren/Ø"]"#, "attendees are a JSON array, blanks dropped: \(extra["attendees"] ?? "nil")")
    check(Set(extra.keys) == ["meetingLink", "eventId", "source", "title", "start", "attendees"], "no other keys")
    // No identity: the id and source keys are left out, title and start stay.
    let anon = ReminderPlanner.plan(
      events: [ReminderEvent(summary: "Walk", start: date("2026-10-01T09:00:00Z"), meetingLink: nil)], leadMinutes: 5, now: now, config: config)[0].extra
    check(anon["eventId"] == nil && anon["source"] == nil && anon["meetingLink"] == "" && anon["title"] == "Walk", "extra without identity")
    check(anon["attendees"] == "[]", "empty attendees")
    // An unknown source is not linked.
    check(ReminderExtra.build(meetingLink: nil, id: "x", source: "notion", title: "t", start: now, attendees: [])["eventId"] == nil, "unknown source")
    // Caps: 8 names of at most 40 scalars, title at most 120.
    let longNames = (0..<12).map { "n\($0)" + String(repeating: "x", count: 60) }
    let capped8 = ReminderExtra.capAttendees(longNames)
    check(capped8.count == 8 && capped8.allSatisfy { $0.unicodeScalars.count <= 40 }, "attendee caps")
    check(ReminderExtra.clip(String(repeating: "é", count: 200), 120).unicodeScalars.count == 120, "title cap")
    let bigTitle = ReminderExtra.build(meetingLink: nil, id: nil, source: nil, title: String(repeating: "t", count: 500), start: now, attendees: [])
    check(bigTitle["title"]?.count == 120, "extra title is capped")
    // The pending-action store written by the notification plugin and collected by the webview.
    let pending = PendingReminderAction.parse(["actionId": "record", "extra": ["title": "Standup", "n": 3], "at": 1_790_000_000.0])
    check(pending?.actionId == "record" && pending?.extra == ["title": "Standup"], "pending action keeps string extras only")
    check(PendingReminderAction.parse(["actionId": "", "at": 1.0]) == nil && PendingReminderAction.parse(["actionId": "record"]) == nil, "bad pending action")

    if failures > 0 { print("\(failures) failure(s)"); exit(1) }
    print("reminder planner: all checks passed")
  }
}
