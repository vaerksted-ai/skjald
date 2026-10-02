import Foundation

// Checks Sources/Features/Calendars/EventMerger.swift (a port of mergeDuplicateEvents in
// frontend/src/services/calendarEvents.ts) on the Mac. Run: skjald-ios/scripts/test-event-merger.sh

var failures = 0
func check(_ ok: Bool, _ name: String) {
    if ok { print("ok   \(name)") } else { print("FAIL \(name)"); failures += 1 }
}

func at(_ hour: Int, _ minute: Int, _ second: Int = 0) -> Date {
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "UTC")!
    return cal.date(from: DateComponents(year: 2026, month: 10, day: 2, hour: hour, minute: minute, second: second))!
}

func event(_ id: String, _ source: String, _ title: String, _ start: Date, attendees: [String] = []) -> UpcomingEvent {
    UpcomingEvent(id: id, key: id, title: title, start: start, source: source, attendees: attendees)
}

// The same meeting on three calendars: Apple wins, the rest fill what it lacks.
do {
    var apple = event("a1", "apple", "Standup", at(9, 0), attendees: ["Ann"])
    apple.meetingLink = nil
    var google = event("g1", "google", "  standup ", at(9, 0, 40), attendees: ["ann", "Bo"])
    google.meetingLink = "https://meet.google.com/x"
    google.location = "Room 2"
    var ms = event("m1", "microsoft", "STANDUP", at(9, 0, 5))
    ms.calendarLink = "https://outlook/m1"
    let merged = EventMerger.merge([apple, google, ms])
    check(merged.count == 1, "same title, same minute: one meeting")
    let m = merged[0]
    check(m.id == "a1" && m.source == "apple", "the first source wins and keeps its id")
    check(m.alsoIds == ["g1", "m1"], "the others' ids are kept")
    check(m.sources == ["apple", "google", "microsoft"], "every source is remembered, in order")
    check(m.meetingLink == "https://meet.google.com/x", "a missing link is filled from a copy")
    check(m.calendarLink == "https://outlook/m1", "the view link is filled from a copy")
    check(m.location == "Room 2", "the place is filled from a copy")
    check(m.attendees == ["Ann", "Bo"], "attendees are joined without repeating, ignoring case")
}

// A different minute or a different title is a different meeting.
do {
    let merged = EventMerger.merge([
        event("1", "apple", "Standup", at(9, 0)),
        event("2", "google", "Standup", at(9, 1)),
        event("3", "google", "Retro", at(9, 0)),
    ])
    check(merged.map(\.id) == ["1", "2", "3"], "different minute or title stays separate")
}

// Whitespace inside the title is collapsed, like the web's replace(/\s+/g, ' ').
do {
    let merged = EventMerger.merge([
        event("1", "apple", "Weekly   sync\tteam", at(10, 0)),
        event("2", "microsoft", "weekly sync team", at(10, 0)),
    ])
    check(merged.count == 1, "inner whitespace is collapsed")
}

// A winner never lists its own id as an "also"; the loser's own alsoIds carry over.
do {
    var first = event("a", "apple", "X", at(11, 0)); first.alsoIds = ["z"]
    var second = event("b", "google", "X", at(11, 0)); second.alsoIds = ["a", "z", "y"]
    let merged = EventMerger.merge([first, second])
    check(merged[0].alsoIds == ["z", "b", "y"], "alsoIds: no self, no repeats, losers' ids carried")
}

// combine: soonest first, stable for equal starts, keys unique, limit applied.
do {
    let apple = [event("a2", "apple", "Later", at(15, 0)), event("a1", "apple", "Tie A", at(13, 0))]
    let other = [event("g1", "google", "Tie B", at(13, 0)), event("g2", "google", "Later", at(15, 0, 10))]
    let all = EventMerger.combine([apple, other], limit: 10)
    check(all.map(\.id) == ["a1", "g1", "a2"], "combine sorts by start, ties keep source order, duplicates join")
    check(Set(all.map(\.key)).count == all.count, "combine gives every row its own key")
    check(all[2].alsoIds == ["g2"] && all[2].sources == ["apple", "google"], "combine keeps the merge result")
    check(EventMerger.combine([apple, other], limit: 2).count == 2, "combine applies the limit")
    check(EventMerger.combine([], limit: 5).isEmpty, "combine of nothing is nothing")
}

// A meeting from only one source is its own source.
do {
    let merged = EventMerger.merge([event("g", "google", "Solo", at(8, 0))])
    check(merged[0].sources == ["google"] && merged[0].alsoIds.isEmpty, "a lone event lists its own source only")
}

if failures > 0 { print("\(failures) failed"); exit(1) }
print("all passed")
