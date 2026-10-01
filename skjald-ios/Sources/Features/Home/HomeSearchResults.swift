import SwiftUI

/// Home search results (design handoff v5): one row per match with the session's title, its date and
/// the matching line in italic... serif. The query is typed in Home's inline field and replaces the
/// list while the field is open. A row opens the session's transcript at that line.
/// (components/ios/IosSearchResults.tsx)
struct HomeSearchResults: View {
    @EnvironmentObject private var model: HomeModel
    let sessions: [TimelineSession]
    let onOpen: (HomeSearchResult) -> Void

    var body: some View {
        let q = (model.search ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let results = model.results(for: sessions)
        let meetings = Set(results.map(\.meetingId)).count
        let resultLine = q.isEmpty
            ? "Type a phrase. Search looks for the words you say."
            : "\(meetings) of \(sessions.count) meetings"

        VStack(alignment: .leading, spacing: 0) {
            Text(resultLine.uppercased())
                .font(Theme.mono(12)).tracking(0.12 * 12)
                .foregroundStyle(Theme.dim)
                .padding(.top, 28).padding(.bottom, 6)
            ForEach(results) { r in
                Button { onOpen(r) } label: {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text(r.title)
                                .font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
                                .foregroundStyle(Theme.foreground)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text(TimelineBuilder.rowWhen(r.startedAt, now: model.now).uppercased())
                                .font(Theme.mono(12)).tracking(0.12 * 12)
                                .foregroundStyle(Theme.dim).fixedSize()
                        }
                        if let hit = r.hit {
                            Text(hit)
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
                Text("Nothing yet. Search looks for the words you type, in every session and every language.")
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
