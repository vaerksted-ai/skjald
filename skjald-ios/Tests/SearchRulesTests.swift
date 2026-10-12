import Foundation

// Run: scripts/test-search-logic.sh

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}

@main
struct Tests {
    static func main() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "UTC")!
        cal.firstWeekday = 2 // Monday
        let iso = ISO8601DateFormatter()
        let now = iso.date(from: "2026-10-14T10:00:00Z")! // a Wednesday

        // Tag chips: each tag once, any casing, sorted, blanks left out.
        check(SearchRules.tags(["Roadmap", nil, "roadmap", "Client", " ", "alpha"]) == ["alpha", "Client", "Roadmap"], "tags \(SearchRules.tags(["Roadmap", nil, "roadmap", "Client", " ", "alpha"]))")
        check(SearchRules.tags([]).isEmpty, "no tags")

        // Date bounds.
        check(SearchRules.fromBound(SearchFilters(), now: now, calendar: cal) == nil, "no chip, no bound")
        check(SearchRules.fromBound(SearchFilters(period: .week), now: now, calendar: cal) == "2026-10-12T00:00:00Z", "week starts Monday")
        check(SearchRules.fromBound(SearchFilters(period: .month), now: now, calendar: cal) == "2026-10-01T00:00:00Z", "month starts on the 1st")
        check(SearchPeriod.week.label == "This week" && SearchPeriod.month.label == "This month", "labels")

        // Which sessions a filter admits.
        let monday = iso.date(from: "2026-10-12T08:00:00Z")!
        let lastWeek = iso.date(from: "2026-10-08T08:00:00Z")!
        let early = iso.date(from: "2026-10-02T08:00:00Z")!
        func admits(_ tag: String?, _ start: Date?, _ f: SearchFilters) -> Bool {
            SearchRules.admits(tag: tag, start: start, filters: f, now: now, calendar: cal)
        }
        check(admits(nil, nil, SearchFilters()), "no filter admits everything")
        check(admits("Client", monday, SearchFilters(tag: "client")), "tag matches in any casing")
        check(!admits("Roadmap", monday, SearchFilters(tag: "client")), "other tag")
        check(!admits(nil, monday, SearchFilters(tag: "client")), "untagged is out when a tag is chosen")
        check(admits(nil, monday, SearchFilters(period: .week)), "this week")
        check(!admits(nil, lastWeek, SearchFilters(period: .week)), "last week is not this week")
        check(admits(nil, lastWeek, SearchFilters(period: .month)), "but it is this month")
        check(!admits(nil, early.addingTimeInterval(-86400 * 3), SearchFilters(period: .month)), "September is not this month")
        check(!admits(nil, nil, SearchFilters(period: .month)), "unknown start is out when a date chip is on")
        check(!admits("Client", lastWeek, SearchFilters(tag: "Client", period: .week)), "both must hold")
        check(SearchFilters().isEmpty && !SearchFilters(tag: "a").isEmpty, "isEmpty")

        // The match: first, case-insensitive, trimmed query.
        let text = "Vi skal tale med Bergman om Prisen i næste uge. Prisen er høj."
        let m = SearchRules.firstMatch(of: "prisen", in: text)
        check(m.map { String(text[$0]) } == "Prisen", "first match keeps the text's casing")
        check(m.map { text.distance(from: text.startIndex, to: $0.lowerBound) } == 28, "first, not last")
        check(SearchRules.firstMatch(of: "  Bergman ", in: text).map { String(text[$0]) } == "Bergman", "query trimmed")
        check(SearchRules.firstMatch(of: "xyz", in: text) == nil, "no match")
        check(SearchRules.firstMatch(of: "  ", in: text) == nil, "blank query")

        check(SearchRules.askAllLabel(query: " pris   i  uge ") == "Ask all meetings about 'pris i uge'", "ask-all row")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
