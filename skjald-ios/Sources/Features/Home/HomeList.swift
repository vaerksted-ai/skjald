import SwiftUI

/// The Home list (design handoff v5): Today's upcoming events, then the groups. Rows are flat on the
/// ground, separated by rules. (components/ios/home/HomeList.tsx, phone sizes: row py 14, title 16.)
struct HomeList: View {
    @EnvironmentObject private var model: HomeModel
    let items: [TimelineItem]
    let onOpen: (String) -> Void
    let onRecordEvent: (UpcomingEvent) -> Void

    var body: some View {
        VStack(spacing: 0) {
            ImportProgressRow()
            HomeEmptyCards()
            ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                switch item {
                case .group(let group):
                    GroupHeader(group: group, isFirst: index == 0) { model.toggleGroup(group.key) }
                case .upcoming(_, let event, let time, let soon, let ongoing):
                    UpcomingRow(event: event, time: time, soon: soon && model.recording == nil, ongoing: ongoing) { onRecordEvent(event) }
                case .session(_, let entry, let when, let unfinished, let fromWatch):
                    SessionRow(entry: entry, when: when, unfinished: unfinished, fromWatch: fromWatch) { onOpen(entry.id) }
                }
            }
        }
    }
}

private struct GroupHeader: View {
    let group: TimelineGroup
    let isFirst: Bool
    let toggle: () -> Void

    var body: some View {
        // The first group sits a little lower, under the header (pt-11); the rest pt-[34px]; pb-2.
        let content = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(group.label.uppercased())
                .font(Theme.mono(12)).tracking(0.14 * 12)
                .foregroundStyle(Theme.dim)
            if let count = group.count {
                Text("\(count)").font(Theme.mono(12)).foregroundStyle(Theme.dimmer)
            }
            if group.foldable {
                Spacer(minLength: 0)
                Icon(ChevronDownGlyph(), size: 12, strokeWidth: 2.2)
                    .foregroundStyle(Theme.dim)
                    .rotationEffect(.degrees(group.folded ? 0 : 180))
                    .animation(.easeInOut(duration: 0.2), value: group.folded)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, isFirst ? 44 : 34)
        .padding(.bottom, 8)

        if group.foldable {
            Button {
                Haptics.select()
                withAnimation(.easeInOut(duration: 0.2)) { toggle() }
            } label: {
                content.frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())
            .accessibilityAddTraits(.isHeader)
            .accessibilityLabel("\(group.label), \(group.count ?? 0)")
            .accessibilityValue(group.folded ? "Folded" : "Open")
            .accessibilityHint(group.folded ? "Opens the group" : "Folds the group")
        } else {
            content.accessibilityAddTraits(.isHeader)
        }
    }
}

private struct UpcomingRow: View {
    let event: UpcomingEvent
    let time: String
    let soon: Bool
    var ongoing = false
    let record: () -> Void
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(spacing: 14) {
            // An event that has started says NOW instead of the time it started.
            Text(ongoing ? "NOW" : time)
                .font(Theme.mono(12)).foregroundStyle(ongoing ? Theme.pink : Theme.muted)
                .frame(width: 44, alignment: .leading)
            Text(event.title)
                .font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
                .foregroundStyle(Theme.foreground)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if soon, let link = event.meetingLink, let url = URL(string: link) {
                Button { openURL(url) } label: {
                    Text("Join").font(Theme.body(13, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .padding(.horizontal, 12).frame(height: 32)
                        .overlay { Capsule().strokeBorder(Theme.cyan.opacity(0.55), lineWidth: Theme.halfHairline) }
                }
                .buttonStyle(.plain)
                .fixedSize()
                .accessibilityLabel("Join \(event.title)")
            }
            if soon {
                PinkRecordChip(action: record).fixedSize()
            }
        }
        .padding(.vertical, 14)
        .overlay(alignment: .top) { Rule() }
        .accessibilityElement(children: soon ? .contain : .combine)
    }
}

private struct SessionRow: View {
    let entry: TimelineEntry
    let when: String
    let unfinished: Bool
    let fromWatch: Bool
    let open: () -> Void

    private var title: Text {
        Text(entry.title).font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
    }

    private var unfinishedMark: Text {
        Text(" · UNFINISHED").font(Theme.mono(12)).tracking(0.08 * 12).foregroundColor(Theme.pink)
    }

    var body: some View {
        Button(action: open) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Group {
                    if fromWatch {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            title.foregroundColor(Theme.foreground)
                            StatusPill(text: "Watch")
                            if unfinished { unfinishedMark }
                        }
                    } else if unfinished {
                        (title.foregroundColor(Theme.foreground) + unfinishedMark)
                    } else {
                        title.foregroundColor(Theme.foreground)
                    }
                }
                .lineSpacing(1.6)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)

                Text(when).font(Theme.mono(12)).foregroundStyle(Theme.dim).fixedSize()
            }
            .padding(.vertical, 14)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .overlay(alignment: .top) { Rule() }
        .fadeInOnAppear()
        .accessibilityLabel("\(entry.title), \(when)\(unfinished ? ", unfinished" : "")\(fromWatch ? ", from Watch" : "")")
    }
}

// `ImportProgressRow` (the top of the list while an import runs) lives with the import feature:
// Features/Import/ImportProgressRow.swift, driven by `ImportJobStore`.

extension Theme {
    /// `bg-gradient-to-r from-[#FF8A5B] via-[#FF4FA3] to-[#7A4BFF]` (the import bar).
    static let sunsetBar = LinearGradient(colors: [Color(hex: 0xFF8A5B), Color(hex: 0xFF4FA3), Color(hex: 0x7A4BFF)],
                                          startPoint: .leading, endPoint: .trailing)
    /// `bg-hairline`: the opaque rule over the ground (download card's bar track).
    static let hairlineFill = Color.dynamic(dark: 0x2B293D, light: 0xE1DFE7)
}
