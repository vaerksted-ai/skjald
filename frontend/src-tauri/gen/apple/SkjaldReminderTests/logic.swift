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
    func r(_ id: Int) -> PlannedReminder { PlannedReminder(id: id, fireAt: now.addingTimeInterval(600), title: "", body: "", category: "", meetingLink: nil) }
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

    if failures > 0 { print("\(failures) failure(s)"); exit(1) }
    print("reminder planner: all checks passed")
  }
}
