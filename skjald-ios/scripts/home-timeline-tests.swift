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
check(!l.contains { $0.contains("Earlier today") }, "events that already ended are left out")
check(l[3] == "S:a:09:30:false:false", "today's session shows its time")
check(l[4] == "G:Coming up:-:open", "later days follow Today under Coming up, uncounted")
check(l[5] == "U:Tomorrow:Fri 09:00:false:false", "a later day's event shows weekday and time, never soon")
check(l[6] == "G:Yesterday:1:open", "Yesterday")
check(l[7] == "S:b:Wed 16:00:true:false", "partial is unfinished; yesterday shows weekday and time")
check(l[8] == "G:Last week:1:open", "Last week counts")
check(l[9] == "S:c:Sun 10:00:false:true", "watch status")
check(l.contains("G:September:1:folded") && l.contains("G:August:1:folded") && l.contains("G:July:1:folded"), "three month groups start folded")
check(l.contains("G:Earlier:3:folded"), "the rest is Earlier, folded")
check(!l.contains { $0.hasPrefix("S:e:") }, "a folded group hides its rows")

let open = labels(TimelineBuilder.build(sessions: sessions, upcoming: [], now: now, unfolded: ["2026-08", "earlier"], calendar: cal))
check(open.contains("G:August:1:open") && open.contains("S:e:3 Aug:false:false"), "an unfolded month shows rows with 'd MMM'")
check(open.contains("S:old:24 Dec 2025:false:false"), "an earlier year shows the year")

// Coming up: the next four only, soonest first, and it opens even with nothing today.
let later = (1...5).map { UpcomingEvent(id: "l\($0)", key: "l\($0)", title: "L\($0)", start: date(2026, 10, 1 + $0, 9, 0), source: "apple") }
let cu = labels(TimelineBuilder.build(sessions: [], upcoming: later.reversed(), now: now, unfolded: [], calendar: cal))
check(cu == ["G:Coming up:-:open", "U:L1:Fri 09:00:false:false", "U:L2:Sat 09:00:false:false", "U:L3:Sun 09:00:false:false", "U:L4:Mon 09:00:false:false"], "Coming up lists the next four, earliest first")
let farOut = UpcomingEvent(id: "f", key: "f", title: "Far", start: date(2026, 10, 20, 9, 0), source: "apple")
check(labels(TimelineBuilder.build(sessions: [], upcoming: [farOut], now: now, unfolded: [], calendar: cal)).last == "U:Far:20 Oct 09:00:false:false", "beyond a week the date leads, the time stays")
check(TimelineBuilder.rowWhen(date(2026, 10, 12, 9, 0), now: now, calendar: cal) == "12 Oct 09:00", "ahead of a week: day and time")

let none = labels(TimelineBuilder.build(sessions: [], upcoming: [], now: now, unfolded: [], calendar: cal))
check(none.isEmpty, "nothing at all gives no groups")
let onlyEvents = labels(TimelineBuilder.build(sessions: [], upcoming: [events[0]], now: now, unfolded: [], calendar: cal))
check(onlyEvents == ["G:Today:-:open", "U:Standup:14:10:true:false"], "Today shows when only events exist")

// MARK: The row's meta line

func meta(_ e: TimelineEntry) -> String { SessionRowMeta(e).parts.map { "\($0.text)|\($0.tone)" }.joined(separator: " / ") }
func e(duration: Double? = 31 * 60, source: String = "recording", state: String? = nil, on: String? = nil, sentTo: String? = nil) -> TimelineEntry {
    TimelineEntry(id: "x", title: "Q3 planning", startedAt: now, status: nil, duration: duration, source: source, state: state, processedOn: on, lastSentTo: sentTo)
}
check(meta(e(state: "ready", on: "device")) == "31 MIN|dim / ON DEVICE|dim / WRITE-UP READY|cyan", "ready: length, on device, cyan state")
check(meta(e(state: "writing", on: "cloud")) == "31 MIN|dim / CLOUD|dim / WRITING|pink", "writing is pink, cloud says CLOUD")
check(meta(e(state: "partial", on: "device")).hasSuffix("UNFINISHED|pink"), "unfinished is pink")
check(meta(e(state: "sent", on: "device", sentTo: "Notion")).hasSuffix("SENT TO NOTION|dim"), "sent names the destination, dim")
check(meta(e(state: "sent", on: "device")).hasSuffix("/ SENT|dim"), "sent with no known name says SENT")
check(meta(e(source: "import", state: "imported", on: "device")).hasSuffix("IMPORTED|dim"), "imported")
check(meta(e(source: "watch", state: "ready", on: "device")) == "31 MIN|dim / WATCH|dim / WRITE-UP READY|cyan", "a watch take shows WATCH in the origin slot")
check(meta(e(state: "ready")) == "31 MIN|dim / WRITE-UP READY|cyan", "no processedOn: nothing is guessed")
check(meta(e(state: nil, on: nil)) == "31 MIN|dim", "no outcome yet: no state, no origin")
check(meta(e(duration: nil, state: nil)) == "", "nothing known: empty meta line")
check(meta(e(duration: 20)) == "1 MIN|dim", "a short take reads 1 MIN, not 0")
check(SessionRowMeta(e(state: "ready", on: "device")).spoken(title: "Q3 planning", when: "09:30") == "Q3 planning, 31 minutes, on device, write-up ready, 09:30", "VoiceOver label")
check(SessionRowMeta(e(duration: 60, state: "sent", on: "cloud", sentTo: "Notion")).spoken(title: "T", when: "Fri") == "T, 1 minute, in Skjald Cloud, sent to Notion, Fri", "VoiceOver: singular minute, cloud, destination")

// Sync: a meeting from another device says where it came from, after the origin and before the state.
var fromMac = e(state: "ready", on: "device")
fromMac.fromDevice = (text: "FROM MAC", spoken: "from Sebastian's Mac")
check(meta(fromMac) == "31 MIN|dim / ON DEVICE|dim / FROM MAC|dim / WRITE-UP READY|cyan", "FROM MAC sits between the origin and the state, dim")
check(SessionRowMeta(fromMac).spoken(title: "Q3", when: "09:30") == "Q3, 31 minutes, on device, from Sebastian's Mac, write-up ready, 09:30", "VoiceOver says the device")
check(meta(e(state: "ready", on: "device")) == "31 MIN|dim / ON DEVICE|dim / WRITE-UP READY|cyan", "no FROM tag for a meeting made here (and none with sync off)")
check(fromMac != e(state: "ready", on: "device"), "the origin is part of a row's identity")

// Professional use: the person or case leads the meta line, in cyan, and VoiceOver says it is filed under it.
var filed = e(state: "ready", on: "device")
filed.subject = "Case 2026-114"
check(meta(filed) == "CASE 2026-114|cyan / 31 MIN|dim / ON DEVICE|dim / WRITE-UP READY|cyan", "the person or case comes first")
check(SessionRowMeta(filed).spoken(title: "Q3", when: "09:30") == "Q3, filed under Case 2026-114, 31 minutes, on device, write-up ready, 09:30", "VoiceOver says what it is filed under")
filed.subject = "   "
check(meta(filed) == meta(e(state: "ready", on: "device")), "a blank subject shows nothing")
check(filed != e(state: "ready", on: "device"), "the subject is part of a row's identity")

// Professional use: a sensitive meeting shows a neutral label and no person or case; others are untouched.
check(SensitiveMeeting.listTitle("Case review Hansen", sensitive: true) == "Sensitive meeting", "a sensitive title is hidden")
check(SensitiveMeeting.listTitle("Case review Hansen", sensitive: false) == "Case review Hansen", "another title is untouched")
check(SensitiveMeeting.listSubject("Case 2026-114", sensitive: true) == nil, "a sensitive meeting shows no person or case")
check(SensitiveMeeting.listSubject("Case 2026-114", sensitive: false) == "Case 2026-114", "another subject is untouched")

let t0 = date(2026, 10, 1, 14, 0)
check(UpcomingMeta.text(start: date(2026, 10, 1, 14, 12), now: t0, ongoing: false, provider: "Zoom") == "IN 12 MIN · JOIN ZOOM", "soon with a link: IN n MIN · JOIN provider")
check(UpcomingMeta.text(start: date(2026, 10, 1, 14, 12), now: t0, ongoing: false, provider: nil) == "IN 12 MIN", "soon without a link")
check(UpcomingMeta.text(start: date(2026, 10, 1, 13, 55), now: t0, ongoing: true, provider: "Google Meet") == "JOIN GOOGLE MEET", "already started: just Join")
check(UpcomingMeta.minutesUntil(t0.addingTimeInterval(30), now: t0) == 1, "under a minute reads 1")
check(UpcomingMeta.spokenJoin(provider: "Zoom", start: date(2026, 10, 1, 14, 12), now: t0, ongoing: false) == "Join Zoom, starts in 12 minutes", "VoiceOver for Join")

print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
