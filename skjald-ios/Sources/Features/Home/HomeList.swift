import SwiftUI

/// The Home list (design handoff v5): Today's upcoming events, then the groups. Rows are flat on the
/// ground, separated by rules. (components/ios/home/HomeList.tsx, phone sizes: row py 14, title 16.)
struct HomeList: View {
    @EnvironmentObject private var model: HomeModel
    let items: [TimelineItem]
    let onOpen: (String) -> Void
    let onRecordEvent: (UpcomingEvent) -> Void

    var body: some View {
        // Dense rows stop growing at accessibility2 (T-04).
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
        .denseTypeSize()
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
                Text("\(count)").font(Theme.mono(12)).foregroundStyle(Theme.dim)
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

/// The colour a meta-line segment is drawn in.
private extension MetaTone {
    var color: Color {
        switch self {
        case .dim: return Theme.dim
        case .cyan: return Theme.cyan
        case .pink: return Theme.pink
        }
    }
}

/// One upcoming event. Under 15 minutes away (or going on) the time says NOW / turns pink and the meta line
/// "IN 12 MIN" sits under the title; a Join pill shows when the event has a call link.
private struct UpcomingRow: View {
    @EnvironmentObject private var model: HomeModel
    let event: UpcomingEvent
    let time: String
    let soon: Bool
    var ongoing = false
    let record: () -> Void
    @Environment(\.openURL) private var openURL
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var preparing = false

    private var joinURL: URL? { event.meetingLink.flatMap(URL.init(string:)) }
    private var provider: String? { event.meetingLink.map(SystemReminderPlanner.platformLabel) }

    private var titleText: some View {
        Text(event.title)
            .font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
            .foregroundStyle(Theme.foreground)
            .lineLimit(typeSize.isAccessibilitySize ? 4 : 1)
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func metaText(_ text: String, color: Color) -> some View {
        Text(text)
            .font(Theme.mono(12)).tracking(0.08 * 12)
            .foregroundStyle(color)
            .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// [time, mono 12, 44 pt column] [title + meta] [Join, Record]. The text part opens the prepare
    /// sheet (what to set up before it starts); Join and Record are their own 44 pt pills.
    var body: some View {
        let meta = soon ? UpcomingMeta.text(start: event.start, now: model.now, ongoing: ongoing, provider: nil) : ""
        HStack(alignment: .center, spacing: 12) {
            Button { preparing = true } label: {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(ongoing && soon ? "NOW" : time)
                        .font(Theme.mono(12)).foregroundStyle(soon ? Theme.pink : Theme.muted)
                        .frame(minWidth: 44, alignment: .leading).fixedSize(horizontal: true, vertical: false)
                    VStack(alignment: .leading, spacing: 4) {
                        titleText
                        if !meta.isEmpty { metaText(meta, color: Theme.dim) }
                    }
                }
                .padding(.vertical, 14)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())
            .accessibilityLabel("\(event.title), \(ongoing && soon ? "now" : time)")
            .accessibilityHint("Opens what to set up before it starts")

            if let url = joinURL, let provider {
                Button { openURL(url) } label: {
                    Text("Join")
                        .font(Theme.body(13, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .padding(.horizontal, 14).frame(minHeight: 44)
                        .background(Theme.cyanFill, in: Capsule())
                        .overlay { Capsule().strokeBorder(Theme.cyanBorder, lineWidth: Theme.halfHairline) }
                        .contentShape(Capsule())
                }
                .buttonStyle(PressStyle(scale: 0.96))
                .fixedSize()
                .accessibilityLabel(UpcomingMeta.spokenJoin(provider: provider, start: event.start, now: model.now, ongoing: ongoing))
                .accessibilityHint("Opens the call")
            }
            // Record is offered only while nothing is being recorded.
            if soon && model.recording == nil {
                PinkRecordChip(height: 44, action: record).fixedSize()
            }
        }
        .overlay(alignment: .top) { Rule() }
        .sheet(isPresented: $preparing) { PrepareEventSheet(event: event, time: time, onRecord: record) }
    }
}

/// A past session: the title (one line) and when, over one mono meta line that never wraps.
private struct SessionRow: View {
    let entry: TimelineEntry
    let when: String
    let unfinished: Bool
    let fromWatch: Bool
    let open: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let meta = SessionRowMeta(entry)
        Button(action: open) {
            VStack(alignment: .leading, spacing: 4) {
                let layout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
                    : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 12))
                layout {
                    Text(entry.title)
                        .font(Theme.body(16, weight: .semibold)).tracking(-0.01 * 16)
                        .foregroundStyle(Theme.foreground)
                        .lineLimit(typeSize.isAccessibilitySize ? 5 : 1)
                        .lineSpacing(1.6)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(when).font(Theme.mono(12)).foregroundStyle(Theme.dim).fixedSize()
                }
                if !meta.parts.isEmpty {
                    metaLine(meta)
                }
            }
            .padding(.vertical, 14)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .overlay(alignment: .top) { Rule() }
        .fadeInOnAppear()
        .accessibilityLabel(meta.spoken(title: entry.title, when: when))
    }

    /// Segments joined by " · ", each in its own colour, on one line.
    private func metaLine(_ meta: SessionRowMeta) -> some View {
        let dot = Text(" · ").foregroundColor(Theme.dim)
        var text = Text("")
        for (i, part) in meta.parts.enumerated() {
            if i > 0 { text = text + dot }
            text = text + Text(part.text).foregroundColor(part.tone.color)
        }
        return text
            .font(Theme.mono(12)).tracking(0.08 * 12)
            .lineLimit(typeSize.isAccessibilitySize || meta.waits ? nil : 1)
            .frame(maxWidth: .infinity, alignment: .leading)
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
