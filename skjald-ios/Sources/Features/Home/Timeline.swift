import Foundation

// A literal port of frontend/src/lib/timeline.ts (the Home list's grouping). Foundation only, so it
// is checked on the Mac by scripts/test-home-timeline.sh without the app or the Rust core.

/// A recorded session as the list needs it (mapped from the core's `TimelineSession`).
struct TimelineEntry: Equatable {
    var id: String
    var title: String
    var startedAt: Date
    /// "sent" | "watch" | "imported" | "partial" | "writing" | "new", or nil.
    var status: String?
}

/// A calendar event later today.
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

    /// The row's right-aligned date: the time today, the weekday this week, else "9 Jul".
    static func rowWhen(_ start: Date, now: Date, calendar: Calendar = .current) -> String {
        let today = calendar.startOfDay(for: now)
        if start >= today { return clock(start, calendar: calendar) }
        if let weekAgo = calendar.date(byAdding: .day, value: -7, to: today), start >= weekAgo {
            return formatter("EEE", calendar: calendar).string(from: start)
        }
        let sameYear = calendar.component(.year, from: start) == calendar.component(.year, from: now)
        return formatter(sameYear ? "d MMM" : "d MMM yyyy", calendar: calendar).string(from: start)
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

        var layout: [(key: String, label: String, foldable: Bool)] = [
            ("today", "Today", false), ("yesterday", "Yesterday", false), ("lastweek", "Last week", false),
        ]
        for mk in monthOrder.prefix(monthGroups) { layout.append((mk, monthLabels[mk] ?? mk, true)) }
        layout.append(("earlier", "Earlier", true))

        var items: [TimelineItem] = []
        for (key, label, foldable) in layout {
            let list = buckets[key] ?? []
            let isToday = key == "today"
            // Today is also where the upcoming events live; the rest are omitted when empty.
            if list.isEmpty && !(isToday && !upcomingToday.isEmpty) { continue }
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
        }
        return items
    }
}
