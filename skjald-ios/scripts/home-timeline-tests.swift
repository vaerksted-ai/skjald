import Foundation

// Checks Sources/Features/Home/Timeline.swift (a port of frontend/src/lib/timeline.ts) on the Mac.
// Run: skjald-ios/scripts/test-home-timeline.sh

var failures = 0
func check(_ ok: Bool, _ name: String) {
    if ok { print("ok   \(name)") } else { print("FAIL \(name)"); failures += 1 }
}

var cal = Calendar(identifier: .gregorian)
cal.timeZone = TimeZone(identifier: "UTC")!
func date(_ y: Int, _ mo: Int, _ d: Int, _ h: Int = 12, _ mi: Int = 0) -> Date {
    cal.date(from: DateComponents(year: y, month: mo, day: d, hour: h, minute: mi))!
}
let now = date(2026, 10, 1, 14, 0)  // a Thursday

func entry(_ id: String, _ start: Date, _ status: String? = nil) -> TimelineEntry {
    TimelineEntry(id: id, title: id, startedAt: start, status: status)
}
func labels(_ items: [TimelineItem]) -> [String] {
    items.map {
        switch $0 {
        case .group(let g): return "G:\(g.label):\(g.count.map(String.init) ?? "-"):\(g.folded ? "folded" : "open")"
        case .upcoming(_, let e, let t, let soon, let ongoing): return "U:\(e.title):\(t):\(soon):\(ongoing)"
        case .session(_, let e, let w, let u, let watch): return "S:\(e.id):\(w):\(u):\(watch)"
        }
    }
}

let sessions = [
    entry("a", date(2026, 10, 1, 9, 30)),
    entry("b", date(2026, 9, 30, 16, 0), "partial"),
    entry("c", date(2026, 9, 27, 10, 0), "watch"),
    entry("d", date(2026, 9, 20, 10, 0)),
    entry("e", date(2026, 8, 3, 10, 0)),
    entry("f", date(2026, 7, 3, 10, 0)),
    entry("g", date(2026, 6, 3, 10, 0)),
    entry("h", date(2026, 5, 3, 10, 0)),
    entry("old", date(2025, 12, 24, 10, 0)),
]
let events = [
    UpcomingEvent(id: "1", key: "k1", title: "Standup", start: date(2026, 10, 1, 14, 10), source: "apple"),
    UpcomingEvent(id: "2", key: "k2", title: "Kunde", start: date(2026, 10, 1, 16, 30), source: "apple"),
    UpcomingEvent(id: "3", key: "k3", title: "Earlier today", start: date(2026, 10, 1, 8, 0), source: "apple"),
    UpcomingEvent(id: "4", key: "k4", title: "Tomorrow", start: date(2026, 10, 2, 9, 0), source: "apple"),
]

// Late to a meeting: it started five minutes ago and is still going on, so it stays in the list, marked ongoing.
let started = UpcomingEvent(id: "5", key: "k5", title: "Started", start: date(2026, 10, 1, 13, 55), source: "apple", end: date(2026, 10, 1, 14, 30))
let ended = UpcomingEvent(id: "6", key: "k6", title: "Ended", start: date(2026, 10, 1, 13, 0), source: "apple", end: date(2026, 10, 1, 13, 45))
let noEndRecent = UpcomingEvent(id: "7", key: "k7", title: "No end", start: date(2026, 10, 1, 13, 40), source: "apple")
let lateList = labels(TimelineBuilder.build(sessions: [], upcoming: [started, ended, noEndRecent], now: now, unfolded: [], calendar: cal))
check(lateList.contains("U:Started:13:55:true:true"), "a meeting that started 5 minutes ago and has not ended is listed, ongoing, with Record")
check(!lateList.contains { $0.contains("Ended") }, "a meeting that has ended is gone")
check(lateList.contains("U:No end:13:40:true:true"), "no end time: counts as an hour long")

let l = labels(TimelineBuilder.build(sessions: sessions, upcoming: events, now: now, unfolded: [], calendar: cal))
check(l[0] == "G:Today:-:open", "Today is first, uncounted, open")
check(l[1] == "U:Standup:14:10:true:false", "an event within 15 minutes is soon")
check(l[2] == "U:Kunde:16:30:false:false", "a later event is not soon")
check(!l.contains { $0.contains("Earlier today") || $0.contains("Tomorrow:") }, "past and tomorrow's events are left out")
check(l[3] == "S:a:09:30:false:false", "today's session shows its time")
check(l[4] == "G:Yesterday:1:open", "Yesterday")
check(l[5] == "S:b:Wed:true:false", "partial is unfinished; yesterday shows the weekday")
check(l[6] == "G:Last week:1:open", "Last week counts")
check(l[7] == "S:c:Sun:false:true", "watch status")
check(l.contains("G:September:1:folded") && l.contains("G:August:1:folded") && l.contains("G:July:1:folded"), "three month groups start folded")
check(l.contains("G:Earlier:3:folded"), "the rest is Earlier, folded")
check(!l.contains { $0.hasPrefix("S:e:") }, "a folded group hides its rows")

let open = labels(TimelineBuilder.build(sessions: sessions, upcoming: [], now: now, unfolded: ["2026-08", "earlier"], calendar: cal))
check(open.contains("G:August:1:open") && open.contains("S:e:3 Aug:false:false"), "an unfolded month shows rows with 'd MMM'")
check(open.contains("S:old:24 Dec 2025:false:false"), "an earlier year shows the year")

let none = labels(TimelineBuilder.build(sessions: [], upcoming: [], now: now, unfolded: [], calendar: cal))
check(none.isEmpty, "nothing at all gives no groups")
let onlyEvents = labels(TimelineBuilder.build(sessions: [], upcoming: [events[0]], now: now, unfolded: [], calendar: cal))
check(onlyEvents == ["G:Today:-:open", "U:Standup:14:10:true:false"], "Today shows when only events exist")

print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
