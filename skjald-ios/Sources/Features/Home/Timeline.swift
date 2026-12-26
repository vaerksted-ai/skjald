import Foundation

// A literal port of frontend/src/lib/timeline.ts (the Home list's grouping). Foundation only, so it
// is checked on the Mac by scripts/test-home-timeline.sh without the app or the Rust core.

/// A recorded session as the list needs it (mapped from the core's `TimelineSession`).
struct TimelineEntry {
    var id: String
    var title: String
    var startedAt: Date
    /// "sent" | "watch" | "imported" | "partial" | "writing" | "new", or nil. The core's old one-word
    /// summary; the row's meta line reads `source`, `state`, `processedOn` and `lastSentTo` instead.
    var status: String?
    /// Seconds, when the core knows the length.
    var duration: Double? = nil
    /// "recording" | "import" | "watch".
    var source: String = "recording"
    /// "writing" | "partial" | "sent" | "imported" | "ready", or nil while there is no outcome.
    var state: String? = nil
    /// "device" | "cloud", or nil when not known (older meetings): the row then says nothing about it.
    var processedOn: String? = nil
    /// The destination that last received the outcome, for "SENT TO {name}".
    var lastSentTo: String? = nil
    /// "FROM MAC" and how VoiceOver says it, for a meeting that came from another device through sync. nil for a
    /// meeting made on this one, and always nil while sync is off.
    var fromDevice: (text: String, spoken: String)? = nil
    /// Why the take waits for Skjald Cloud (`CloudWaitReason.rawValue`), or nil. Shown in place of the state
    /// while nothing is being written.
    var waitingReason: String? = nil
    /// The "Person or case" the meeting is filed under (Settings > Professional use). nil while that is off.
    var subject: String? = nil
}

extension TimelineEntry: Equatable {
    static func == (a: TimelineEntry, b: TimelineEntry) -> Bool {
        a.id == b.id && a.title == b.title && a.startedAt == b.startedAt && a.status == b.status && a.duration == b.duration
            && a.source == b.source && a.state == b.state && a.processedOn == b.processedOn && a.lastSentTo == b.lastSentTo
            && a.waitingReason == b.waitingReason && a.subject == b.subject
            && a.fromDevice?.text == b.fromDevice?.text && a.fromDevice?.spoken == b.fromDevice?.spoken
    }
}

/// The colour a meta-line segment is drawn in; the view maps it to a `Theme` colour.
enum MetaTone: Equatable { case dim, cyan, pink }

/// A session row's second line, `{length} · {ON DEVICE | CLOUD | WATCH} · {FROM MAC} · {STATE}`, as plain data so the
/// rules (what shows, in which colour, what VoiceOver reads) are checked on the Mac. A part with nothing
/// to say is left out rather than guessed.
struct SessionRowMeta: Equatable {
    struct Part: Equatable {
        var text: String
        var tone: MetaTone
        /// How VoiceOver says it ("31 minutes", "on device", "sent to Notion").
        var spoken: String
    }
    var parts: [Part]

    init(_ entry: TimelineEntry) {
        var parts: [Part] = []
        if let seconds = entry.duration, seconds > 0 {
            let minutes = max(1, Int((seconds / 60).rounded()))
            parts.append(Part(text: "\(minutes) MIN", tone: .dim, spoken: "\(minutes) \(minutes == 1 ? "minute" : "minutes")"))
        }
        if entry.source == "watch" {
            parts.append(Part(text: "WATCH", tone: .dim, spoken: "from Watch"))
        } else if entry.processedOn == "device" {
            parts.append(Part(text: "ON DEVICE", tone: .dim, spoken: "on device"))
        } else if entry.processedOn == "cloud" {
            parts.append(Part(text: "CLOUD", tone: .dim, spoken: "in Skjald Cloud"))
        }
        if let subject = entry.subject?.trimmingCharacters(in: .whitespacesAndNewlines), !subject.isEmpty {
            parts.insert(Part(text: subject.uppercased(), tone: .cyan, spoken: "filed under \(subject)"), at: 0)
        }
        if let from = entry.fromDevice { parts.append(Part(text: from.text, tone: .dim, spoken: from.spoken)) }
        if let waiting = Self.waiting(entry) {
            parts.append(waiting)
        } else if let state = Self.state(entry) {
            parts.append(state)
        }
        self.parts = parts
        self.waits = Self.waiting(entry) != nil
    }

    /// True when the state part is "waiting for Skjald Cloud": a longer sentence that may wrap.
    private(set) var waits = false

    /// A take waiting for Cloud says why, unless it is being written right now (then WRITING is the truth).
    static func waiting(_ entry: TimelineEntry) -> Part? {
        guard let word = entry.waitingReason, entry.state != "writing", entry.state != "ready", entry.state != "sent" else { return nil }
        let reason = CloudWaitReason(word: word)
        return Part(text: CloudWaitCopy.rowState(reason).uppercased(),
                    tone: CloudWaitCopy.needsAttention(reason) ? .pink : .dim,
                    spoken: CloudWaitCopy.spoken(reason))
    }

    /// WRITE-UP READY cyan, WRITING and UNFINISHED pink, SENT TO {name} and IMPORTED dim; nil for no state.
    static func state(_ entry: TimelineEntry) -> Part? {
        switch entry.state {
        case "ready": return Part(text: "WRITE-UP READY", tone: .cyan, spoken: "write-up ready")
        case "writing": return Part(text: "WRITING", tone: .pink, spoken: "writing")
        case "partial": return Part(text: "UNFINISHED", tone: .pink, spoken: "unfinished")
        case "imported": return Part(text: "IMPORTED", tone: .dim, spoken: "imported")
        case "sent":
            let name = entry.lastSentTo?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return name.isEmpty
                ? Part(text: "SENT", tone: .dim, spoken: "sent")
                : Part(text: "SENT TO \(name.uppercased())", tone: .dim, spoken: "sent to \(name)")
        default: return nil
        }
    }

    /// "Q3 planning, 31 minutes, on device, write-up ready, 09:30": the title first, then the meta line, then when.
    func spoken(title: String, when: String) -> String {
        ([title] + parts.map(\.spoken) + [when]).joined(separator: ", ")
    }
}

/// An upcoming event's second line.
enum UpcomingMeta {
    /// Whole minutes until `start`, rounded up and never below 1 ("IN 1 MIN" until it starts).
    static func minutesUntil(_ start: Date, now: Date) -> Int {
        max(1, Int((start.timeIntervalSince(now) / 60).rounded(.up)))
    }

    /// "IN 12 MIN · JOIN ZOOM" (the whole line is the Join link); "JOIN ZOOM" once it has started;
    /// "IN 12 MIN" with no link. `provider` is the call's name ("Zoom", "Google Meet", "Video call").
    static func text(start: Date, now: Date, ongoing: Bool, provider: String?) -> String {
        var parts: [String] = []
        if !ongoing { parts.append("IN \(minutesUntil(start, now: now)) MIN") }
        if let provider { parts.append("JOIN \(provider.uppercased())") }
        return parts.joined(separator: " · ")
    }

    /// VoiceOver for the Join link: "Join Zoom, starts in 12 minutes".
    static func spokenJoin(provider: String, start: Date, now: Date, ongoing: Bool) -> String {
        if ongoing { return "Join \(provider)" }
        let m = minutesUntil(start, now: now)
        return "Join \(provider), starts in \(m) \(m == 1 ? "minute" : "minutes")"
    }
}

/// A calendar event: later today, or (under "Coming up") on a later day.
struct UpcomingEvent: Equatable, Identifiable {
    var id: String
    var key: String
    var title: String
    var start: Date
    /// "apple" | "google" | "microsoft": the source that won a duplicate (see `EventMerger`).
    var source: String
    /// The other attendees' names (never the person).
    var attendees: [String] = []
    var meetingLink: String? = nil
    /// The event's page in its calendar ("View"), where the source has one.
    var calendarLink: String? = nil
    var location: String? = nil
    var end: Date? = nil
    /// Every source that listed the meeting (empty means just `source`); see `EventMerger`.
    var sources: [String] = []
    /// The other sources' ids for the same meeting, kept so a later write-back can find it.
    var alsoIds: [String] = []
}

struct TimelineGroup: Equatable {
    var key: String
    var label: String
    /// nil for Today, which is not counted.
    var count: Int?
    /// Months and "Earlier" fold; Today, Yesterday and Last week do not.
    var foldable: Bool
    var folded: Bool
}

enum TimelineItem: Equatable, Identifiable {
    case group(TimelineGroup)
    case upcoming(key: String, event: UpcomingEvent, time: String, soon: Bool, ongoing: Bool)
    case session(key: String, entry: TimelineEntry, when: String, unfinished: Bool, fromWatch: Bool)

    var id: String {
        switch self {
        case .group(let g): return "g-\(g.key)"
        case .upcoming(let key, _, _, _, _): return key
        case .session(let key, _, _, _, _): return key
        }
    }
}

enum TimelineBuilder {
    /// An upcoming row gets the Record pill when the event starts within this.
    static let soonInterval: TimeInterval = 15 * 60
    /// How long an event with no end time counts as going on.
    static let defaultEventLength: TimeInterval = 60 * 60
    /// How many month groups sit below Last week before the rest is "Earlier".
    static let monthGroups = 3
    /// How many meetings from later days "Coming up" lists.
    static let comingUpLimit = 4

    private static func formatter(_ pattern: String, calendar: Calendar) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = calendar
        f.timeZone = calendar.timeZone
        f.dateFormat = pattern
        return f
    }

    static func monthKey(_ date: Date, calendar: Calendar = .current) -> String {
        formatter("yyyy-MM", calendar: calendar).string(from: date)
    }

    private static func monthLabel(_ date: Date, now: Date, calendar: Calendar) -> String {
        let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
        return formatter(sameYear ? "MMMM" : "MMMM yyyy", calendar: calendar).string(from: date)
    }

    /// 24-hour "HH:mm", as date-fns `format(d, 'HH:mm')`.
    static func clock(_ date: Date, calendar: Calendar = .current) -> String {
        formatter("HH:mm", calendar: calendar).string(from: date)
    }

    /// The row's right-aligned date, one format for past and upcoming rows: the time today, "Tue 09:30"
    /// within a week either side, else "9 Jul" ("9 Jul 10:00" ahead, where the time matters).
    static func rowWhen(_ start: Date, now: Date, calendar: Calendar = .current) -> String {
        let today = calendar.startOfDay(for: now)
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: today) ?? today
        if start >= today && start < tomorrow { return clock(start, calendar: calendar) }
        if let weekAgo = calendar.date(byAdding: .day, value: -7, to: today),
           let weekAhead = calendar.date(byAdding: .day, value: 7, to: today),
           start >= weekAgo && start < weekAhead {
            return formatter("EEE HH:mm", calendar: calendar).string(from: start)
        }
        let sameYear = calendar.component(.year, from: start) == calendar.component(.year, from: now)
        let day = formatter(sameYear ? "d MMM" : "d MMM yyyy", calendar: calendar).string(from: start)
        return start > now ? "\(day) \(clock(start, calendar: calendar))" : day
    }

    /// `sessions` newest first, as the core returns them.
    static func build(
        sessions: [TimelineEntry], upcoming: [UpcomingEvent], now: Date, unfolded: Set<String>,
        calendar: Calendar = .current
    ) -> [TimelineItem] {
        let today = calendar.startOfDay(for: now)
        let yesterday = calendar.date(byAdding: .day, value: -1, to: today) ?? today
        let weekStart = calendar.date(byAdding: .day, value: -7, to: today) ?? today

        var buckets: [String: [TimelineEntry]] = [:]
        var monthOrder: [String] = []
        var monthLabels: [String: String] = [:]
        for s in sessions {
            let key: String
            if s.startedAt >= today { key = "today" }
            else if s.startedAt >= yesterday { key = "yesterday" }
            else if s.startedAt >= weekStart { key = "lastweek" }
            else {
                let mk = monthKey(s.startedAt, calendar: calendar)
                if monthLabels[mk] == nil {
                    monthLabels[mk] = monthLabel(s.startedAt, now: now, calendar: calendar)
                    monthOrder.append(mk)
                }
                key = (monthOrder.firstIndex(of: mk) ?? 0) < monthGroups ? mk : "earlier"
            }
            buckets[key, default: []].append(s)
        }

        // Today's events: the ones still to come, and the ones going on right now (someone who joins a
        // few minutes late still needs the row, with its Record button).
        func isOngoing(_ event: UpcomingEvent) -> Bool {
            event.start <= now && (event.end ?? event.start.addingTimeInterval(defaultEventLength)) > now
        }
        let upcomingToday = upcoming
            .filter { ($0.start > now && calendar.isDate($0.start, inSameDayAs: now)) || isOngoing($0) }
            .sorted { $0.start < $1.start }

        // Meetings on later days, so Home is not blank on an evening with nothing left today. The next few
        // only, under their own heading right after Today.
        let tomorrowStart = calendar.date(byAdding: .day, value: 1, to: today) ?? today
        let comingUp = upcoming
            .filter { $0.start >= tomorrowStart }
            .sorted { $0.start < $1.start }
            .prefix(comingUpLimit)

        var layout: [(key: String, label: String, foldable: Bool)] = [
            ("today", "Today", false), ("yesterday", "Yesterday", false), ("lastweek", "Last week", false),
        ]
        for mk in monthOrder.prefix(monthGroups) { layout.append((mk, monthLabels[mk] ?? mk, true)) }
        layout.append(("earlier", "Earlier", true))

        var items: [TimelineItem] = []
        func pushComingUp() {
            if comingUp.isEmpty { return }
            items.append(.group(TimelineGroup(key: "comingup", label: "Coming up", count: nil, foldable: false, folded: false)))
            for event in comingUp {
                items.append(.upcoming(
                    key: "up-\(event.key)", event: event, time: rowWhen(event.start, now: now, calendar: calendar),
                    soon: false, ongoing: false))
            }
        }
        for (key, label, foldable) in layout {
            let list = buckets[key] ?? []
            let isToday = key == "today"
            // Today is also where the upcoming events live; the rest are omitted when empty.
            if list.isEmpty && !(isToday && !upcomingToday.isEmpty) {
                if isToday { pushComingUp() }
                continue
            }
            let folded = foldable && !unfolded.contains(key)
            items.append(.group(TimelineGroup(key: key, label: label, count: isToday ? nil : list.count, foldable: foldable, folded: folded)))
            if isToday {
                for event in upcomingToday {
                    items.append(.upcoming(
                        key: "up-\(event.key)", event: event, time: clock(event.start, calendar: calendar),
                        soon: event.start.timeIntervalSince(now) <= soonInterval, ongoing: isOngoing(event)))
                }
            }
            if folded { continue }
            for s in list {
                items.append(.session(
                    key: "s-\(s.id)", entry: s, when: rowWhen(s.startedAt, now: now, calendar: calendar),
                    unfinished: s.status == "partial", fromWatch: s.status == "watch"))
            }
            if isToday { pushComingUp() }
        }
        return items
    }
}

/// Professional use: a meeting marked sensitive shows a neutral label where its title would be, and no person or case,
/// in the Home list and in notifications. The real title is only shown after the meeting is opened (Face ID or passcode).
enum SensitiveMeeting {
    static let label = "Sensitive meeting"

    static func listTitle(_ title: String, sensitive: Bool) -> String { sensitive ? label : title }

    static func listSubject(_ subject: String?, sensitive: Bool) -> String? { sensitive ? nil : subject }
}
