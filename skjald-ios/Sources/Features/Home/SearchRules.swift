import Foundation

// Home search's pure rules: the filter chips, the date bounds they pass to the core, which sessions a
// filter admits and where the matched word sits in a hit line. Foundation only, so
// scripts/test-search-logic.sh can run them on the Mac.

/// The date chips. They exclude each other.
enum SearchPeriod: String, CaseIterable, Equatable {
    case week, month

    var label: String { self == .week ? "This week" : "This month" }

    /// The first instant of the current week or month.
    func start(now: Date, calendar: Calendar) -> Date {
        let component: Calendar.Component = self == .week ? .weekOfYear : .month
        return calendar.dateInterval(of: component, for: now)?.start ?? now
    }
}

/// What the chips narrow the search to.
struct SearchFilters: Equatable {
    var tag: String?
    var period: SearchPeriod?

    var isEmpty: Bool { tag == nil && period == nil }
}

enum SearchRules {
    /// The tag chips: the tags the sessions carry, each once (any casing), sorted.
    static func tags(_ sessionTags: [String?]) -> [String] {
        var seen = Set<String>()
        var out: [String] = []
        for case let tag? in sessionTags {
            let name = tag.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty, seen.insert(name.lowercased()).inserted else { continue }
            out.append(name)
        }
        return out.sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
    }

    /// The `from` bound (RFC3339) for the core's search, or nil with no date chip. The core keeps
    /// sessions that started at or after it.
    static func fromBound(_ filters: SearchFilters, now: Date, calendar: Calendar = .current) -> String? {
        guard let period = filters.period else { return nil }
        return ISO8601DateFormatter().string(from: period.start(now: now, calendar: calendar))
    }

    /// Whether the filters admit a session. The core applies the same rules to lines; this one is for
    /// sessions whose title matched, and for the "of N meetings" count.
    static func admits(tag: String?, start: Date?, filters: SearchFilters, now: Date, calendar: Calendar = .current) -> Bool {
        if let wanted = filters.tag, tag?.caseInsensitiveCompare(wanted) != .orderedSame { return false }
        if let period = filters.period {
            guard let start, start >= period.start(now: now, calendar: calendar) else { return false }
        }
        return true
    }

    /// The first case-insensitive occurrence of `query` in `text`, for marking the hit.
    static func firstMatch(of query: String, in text: String) -> Range<String.Index>? {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !needle.isEmpty else { return nil }
        return text.range(of: needle, options: .caseInsensitive)
    }

    /// The row in the results that hands the question to Ask: all meetings, the query prefilled.
    static func askAllLabel(query: String) -> String {
        let words = query.split(whereSeparator: { $0.isWhitespace || $0.isNewline }).joined(separator: " ")
        return "Ask all meetings about '\(words)'"
    }
}
