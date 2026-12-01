import SwiftUI

/// Home search results (design handoff v5): one row per match with the session's title, its date and
/// the matching line in serif. The query is typed in Home's inline field and replaces the
/// list while the field is open. A row opens the session's transcript at that line.
/// (components/ios/IosSearchResults.tsx)
///
/// Under the field: a row of filter chips (This week, This month, and the tags the sessions carry)
/// that the core's search applies, and, once there is a query, the row that asks all meetings about it.
/// The matched word is marked in each line.
struct HomeSearchResults: View {
    @EnvironmentObject private var model: HomeModel
    let sessions: [TimelineSession]
    let onOpen: (HomeSearchResult) -> Void
    let onAskAll: (String) -> Void

    var body: some View {
        let q = (model.search ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let results = model.results(for: sessions)
        let meetings = Set(results.map(\.meetingId)).count
        // "Of N" counts the meetings the chips leave in.
        let inScope = sessions.filter(model.admits).count
        let resultLine = q.isEmpty
            ? "Type a phrase. Search reads meaning across languages."
            : "\(meetings) of \(inScope) meetings"

        VStack(alignment: .leading, spacing: 0) {
            Text(resultLine.uppercased())
                .font(Theme.mono(12)).tracking(0.12 * 12)
                .foregroundStyle(Theme.dim)
                .padding(.top, 28).padding(.bottom, 6)
            SearchFilterChips(tags: model.tagChips(for: sessions))
            if !q.isEmpty {
                Button { onAskAll(q) } label: {
                    HStack(spacing: 10) {
                        Image(systemName: "arrow.up")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Theme.cyan)
                        Text(SearchRules.askAllLabel(query: q))
                            .font(Theme.body(15, weight: .semibold))
                            .foregroundStyle(Theme.cyan)
                            .lineLimit(1).truncationMode(.tail)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 48)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.cyanFill, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay { RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.cyanBorder, lineWidth: Theme.halfHairline) }
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressStyle(scale: 0.98))
                .padding(.vertical, 8)
                .accessibilityLabel(SearchRules.askAllLabel(query: q))
                .accessibilityHint("Opens Ask with this as the question. Nothing is asked until you send it.")
            }
            ForEach(results) { r in
                Button { onOpen(r) } label: {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text(r.title)
                                .font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
                                .foregroundStyle(Theme.foreground)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text(TimelineBuilder.rowWhen(r.startedAt, now: model.now))
                                .font(Theme.mono(12))
                                .foregroundStyle(Theme.dim).fixedSize()
                        }
                        if let hit = r.hit {
                            Text(Self.marked(hit, query: q))
                                .font(Theme.serif(16)).lineSpacing(16 * 0.2)
                                .foregroundStyle(Theme.muted)
                                .multilineTextAlignment(.leading)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .padding(.vertical, 14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(RowPressStyle())
                .overlay(alignment: .top) { Rule() }
            }
            if model.searched && results.isEmpty {
                Text("Nothing yet. Search reads meaning across languages, so try a phrase.")
                    .font(Theme.serif(17)).lineSpacing(17 * 0.3)
                    .foregroundStyle(Theme.muted)
                    .padding(.vertical, 16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .overlay(alignment: .top) { Rule() }
            }
        }
        .fadeInOnAppear()
    }
}

extension HomeSearchResults {
    /// `hit` with the first occurrence of `query` marked: foreground on pink at 22 %. (A SwiftUI text
    /// run has no corner radius, so the web's radius 3 is square here.)
    static func marked(_ hit: String, query: String) -> AttributedString {
        var text = AttributedString(hit)
        guard let found = SearchRules.firstMatch(of: query, in: hit),
              let lower = AttributedString.Index(found.lowerBound, within: text),
              let upper = AttributedString.Index(found.upperBound, within: text)
        else { return text }
        text[lower..<upper].foregroundColor = Theme.foreground
        text[lower..<upper].backgroundColor = Theme.pink.opacity(0.22)
        return text
    }
}

/// The filter chips under the search field: This week / This month (one at a time), then one tag.
/// Tapping a chosen chip clears it.
private struct SearchFilterChips: View {
    @EnvironmentObject private var model: HomeModel
    let tags: [String]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                chip("Any time", selected: model.filters.period == nil) { model.filters.period = nil }
                ForEach(SearchPeriod.allCases, id: \.self) { period in
                    chip(period.label, selected: model.filters.period == period) {
                        model.filters.period = period
                    }
                }
                ForEach(tags, id: \.self) { tag in
                    chip(tag, selected: model.filters.tag?.caseInsensitiveCompare(tag) == .orderedSame) {
                        let on = model.filters.tag?.caseInsensitiveCompare(tag) == .orderedSame
                        model.filters.tag = on ? nil : tag
                    }
                }
            }
            .padding(.horizontal, 1)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Filters")
    }

    private func chip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(13, weight: .semibold))
                .foregroundStyle(selected ? Theme.cyan : Theme.foreground)
                .lineLimit(1)
                .padding(.horizontal, 14).frame(minHeight: 44)
                .background(selected ? Theme.cyanFill : Color.clear, in: Capsule())
                .overlay(Capsule().strokeBorder(selected ? Theme.cyanBorder : Theme.border, lineWidth: Theme.halfHairline))
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .accessibilityLabel(title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
