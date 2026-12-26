import SwiftUI

// Linking a meeting to a calendar event (the prototype's "Linked to ... Change" row, the "Was this ...?" card and
// the "Which meeting was this?" sheet).
//
// SEAMS (nothing here is invented, but two pieces of the core are missing):
//  - The core stores `meetings.calendar_event_id` when a take is started from an event, and gives the session
//    `calendarEvent` (id, source, attendees). It has NO call to link an existing meeting to an event afterwards.
//    So a link made here is kept on the device (`SessionCalendarSeam.persistLink`, UserDefaults) and replaces the
//    core's for display and for the invite names. When the core grows `link_calendar_event`, replace `persistLink`.
//  - Writing the outcome into the event's notes needs a write-capable calendar client (EventKit is opened
//    read-only; Google/Outlook have no write scope). `writeBack` is nil, so the toast says only "Linked."
//  - Past events come from Apple Calendar (EventKit). Google and Outlook only list upcoming events, so a past
//    meeting from those calendars is offered only if Apple Calendar also shows it.

/// The event a meeting is linked to.
struct LinkedEvent: Codable, Equatable {
    var id: String
    var source: String
    var title: String
    var start: Date
    var end: Date?
    var attendees: [String]
}

struct SessionCalendarSeam {
    /// Events starting in the range, soonest first.
    var events: (Date, Date) async -> [UpcomingEvent]
    var storedLink: (String) -> LinkedEvent?
    /// nil removes the link.
    var persistLink: (String, LinkedEvent?) -> Void
    /// Adds the outcome to the event's notes; returns whether it did. nil: not supported (see above).
    var writeBack: ((LinkedEvent, String) async -> Bool)?

    private static func key(_ id: String) -> String { "skjald.session-event-link.\(id)" }

    static var current = SessionCalendarSeam(
        events: { from, to in
            let reader = AppleCalendarReader()
            return reader.events(from: from, to: to, limit: 80)
        },
        storedLink: { id in
            guard let data = UserDefaults.standard.data(forKey: SessionCalendarSeam.key(id)) else { return nil }
            return try? JSONDecoder().decode(LinkedEvent.self, from: data)
        },
        persistLink: { id, link in
            if let link, let data = try? JSONEncoder().encode(link) {
                UserDefaults.standard.set(data, forKey: SessionCalendarSeam.key(id))
            } else {
                UserDefaults.standard.removeObject(forKey: SessionCalendarSeam.key(id))
            }
        },
        writeBack: nil
    )
}

enum SessionCalendarText {
    static func when(_ date: Date) -> String {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("EEE d MMM HH:mm")
        return f.string(from: date)
    }

    static func time(_ date: Date) -> String {
        let f = DateFormatter()
        f.setLocalizedDateFormatFromTemplate("HH:mm")
        return f.string(from: date)
    }

    static func people(_ names: [String]) -> String {
        guard !names.isEmpty else { return "" }
        let first = names.prefix(3).joined(separator: ", ")
        return names.count > 3 ? "\(first) +\(names.count - 3)" : first
    }
}

@MainActor
final class SessionCalendarLinkModel: ObservableObject {
    @Published private(set) var linked: LinkedEvent?
    /// The event this meeting probably was (it overlapped the start), asked about until answered.
    @Published private(set) var suggestion: UpcomingEvent?
    @Published var sheetOpen = false
    @Published var query = ""
    @Published private(set) var candidates: [UpcomingEvent] = []

    var toast: (String, String?) -> Void = { _, _ in }
    private var meetingId = ""
    private var startedAt: Date?

    private var dismissedKey: String { "skjald.session-event-suggestion-dismissed.\(meetingId)" }

    func refresh(session: SessionView) async {
        meetingId = session.id
        startedAt = Formatting.date(session.startedAt)
        let seam = SessionCalendarSeam.current
        if let stored = seam.storedLink(session.id) {
            linked = stored
            suggestion = nil
            return
        }
        guard let start = startedAt else { return }
        if let core = session.calendarEvent {
            // Recorded from an event: find its title among the day's events, else say only that it is linked.
            let found = await seam.events(start.addingTimeInterval(-6 * 3600), start.addingTimeInterval(6 * 3600))
                .first { $0.id == core.id || $0.alsoIds.contains(core.id) }
            linked = LinkedEvent(
                id: core.id, source: core.source, title: found?.title ?? "a calendar event", start: found?.start ?? start,
                end: found?.end, attendees: found?.attendees ?? core.attendees)
            suggestion = nil
            return
        }
        linked = nil
        guard !UserDefaults.standard.bool(forKey: dismissedKey) else { suggestion = nil; return }
        let near = await seam.events(start.addingTimeInterval(-3600), start.addingTimeInterval(3600))
        suggestion = Self.bestMatch(near, around: start)
    }

    /// The event that was on when the recording began (10 minutes either side), the nearest start first.
    static func bestMatch(_ events: [UpcomingEvent], around start: Date) -> UpcomingEvent? {
        events
            .filter { e in
                let end = e.end ?? e.start.addingTimeInterval(3600)
                return start >= e.start.addingTimeInterval(-600) && start <= end
            }
            .min { abs($0.start.timeIntervalSince(start)) < abs($1.start.timeIntervalSince(start)) }
    }

    func dismissSuggestion() {
        UserDefaults.standard.set(true, forKey: dismissedKey)
        suggestion = nil
    }

    func openSheet() {
        query = ""
        sheetOpen = true
        Task { await loadCandidates() }
    }

    func closeSheet() {
        sheetOpen = false
        query = ""
        // Closing without a choice also answers "Was this ...?".
        if linked == nil, suggestion != nil { dismissSuggestion() }
    }

    private func loadCandidates() async {
        guard let start = startedAt else { return }
        candidates = await SessionCalendarSeam.current.events(start.addingTimeInterval(-12 * 3600), start.addingTimeInterval(12 * 3600))
    }

    var filtered: [UpcomingEvent] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return candidates }
        return candidates.filter { $0.title.lowercased().contains(q) || $0.attendees.contains { $0.lowercased().contains(q) } }
    }

    func link(_ event: UpcomingEvent) {
        let link = LinkedEvent(id: event.id, source: event.source, title: event.title, start: event.start, end: event.end, attendees: event.attendees)
        let seam = SessionCalendarSeam.current
        seam.persistLink(meetingId, link)
        linked = link
        suggestion = nil
        sheetOpen = false
        query = ""
        Task {
            let wrote = await seam.writeBack?(link, meetingId) ?? false
            toast("Linked.", wrote ? "Outcome added to the event notes." : nil)
        }
    }

    /// "Not a calendar meeting": no link, and no more questions about it.
    func unlink() {
        SessionCalendarSeam.current.persistLink(meetingId, nil)
        UserDefaults.standard.set(true, forKey: dismissedKey)
        linked = nil
        suggestion = nil
        sheetOpen = false
        query = ""
    }
}

// MARK: - Outcome tab pieces

/// "Linked to {event} · {when}  Change".
struct CalendarLinkRow: View {
    @ObservedObject var link: SessionCalendarLinkModel

    var body: some View {
        if let linked = link.linked {
            Button { link.openSheet() } label: {
                HStack(spacing: 8) {
                    Image(systemName: "calendar")
                        .font(.system(size: 14, weight: .medium))
                        .accessibilityHidden(true)
                    Text("Linked to \(linked.title) \u{00B7} \(SessionCalendarText.when(linked.start))")
                        .font(Theme.body(14, weight: .semibold))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Text("Change")
                        .font(Theme.body(14))
                        .foregroundStyle(Theme.dim)
                }
                .foregroundStyle(Theme.cyan)
                .frame(minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.top, 2)
            .accessibilityLabel("Linked to \(linked.title), \(SessionCalendarText.when(linked.start)). Change")
        }
    }
}

/// "Was this {event}?" with Link it, Choose another and No.
struct CalendarSuggestionCard: View {
    @ObservedObject var link: SessionCalendarLinkModel

    var body: some View {
        if link.linked == nil, let event = link.suggestion {
            VStack(alignment: .leading, spacing: 0) {
                Text("Was this \(event.title)?")
                    .font(Theme.body(15, weight: .semibold)).leading(15, 1.35)
                    .foregroundStyle(Theme.foreground)
                Text([SessionCalendarText.time(event.start), SessionCalendarText.people(event.attendees)].filter { !$0.isEmpty }.joined(separator: " \u{00B7} "))
                    .font(Theme.body(13))
                    .foregroundStyle(Theme.muted)
                    .padding(.top, 3)
                HStack(spacing: 8) {
                    Button { link.link(event) } label: {
                        Text("Link it")
                            .font(Theme.body(14, weight: .semibold))
                            .foregroundStyle(SessionStyle.onSunset)
                            .padding(.horizontal, 18)
                            .frame(minHeight: 44)
                            .background(Theme.sunsetDeep, in: Capsule())
                    }
                    .sessionPress()
                    SessionOutlineButton(title: "Choose another", horizontal: 16) { link.openSheet() }
                    Button { link.dismissSuggestion() } label: {
                        Text("No")
                            .font(Theme.body(14))
                            .foregroundStyle(Theme.dim)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                .padding(.top, 12)
            }
            .padding(.horizontal, 16).padding(.vertical, 14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .sessionGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .padding(.top, 14)
            .transition(.opacity)
        }
    }
}

/// "Which meeting was this?"
struct CalendarLinkSheet: View {
    @ObservedObject var link: SessionCalendarLinkModel

    var body: some View {
        SheetBody {
            Text("Which meeting was this?")
                .font(Theme.body(24, weight: .bold)).leading(24, 1.1)
                .tracking(SessionStyle.tracking(-0.03, size: 24))
                .foregroundStyle(Theme.foreground)
            Text("The title, time and people come from the event. Nothing else is read from your calendar.")
                .font(Theme.body(14)).leading(14, 1.45)
                .foregroundStyle(Theme.muted)
                .padding(.top, 6)

            HStack(spacing: 9) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(Theme.dim)
                TextField("", text: $link.query, prompt: Text("Search events").foregroundColor(Theme.dim))
                    .font(Theme.body(16))
                    .foregroundStyle(Theme.foreground)
                    .submitLabel(.search)
                    .accessibilityLabel("Search events")
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 46)
            .sessionGlass(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .padding(.top, 14)

            VStack(spacing: 0) {
                ForEach(link.filtered, id: \.key) { event in
                    VStack(spacing: 0) {
                        SessionRule()
                        Button { link.link(event) } label: {
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(event.title).font(Theme.body(16, weight: .semibold)).foregroundStyle(Theme.foreground)
                                        .multilineTextAlignment(.leading)
                                    let who = SessionCalendarText.people(event.attendees)
                                    if !who.isEmpty {
                                        Text(who).font(Theme.body(13)).foregroundStyle(Theme.muted)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                Text(SessionCalendarText.time(event.start))
                                    .font(Theme.mono(12)).foregroundStyle(Theme.dim)
                            }
                            .padding(.vertical, 14)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                if link.filtered.isEmpty {
                    Text(link.query.isEmpty ? "No events around this meeting." : "No event matches.")
                        .font(Theme.body(14)).foregroundStyle(Theme.dim)
                        .padding(.vertical, 18)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.top, 6)

            Button { link.unlink() } label: {
                Text("Not a calendar meeting")
                    .font(Theme.body(15, weight: .medium))
                    .foregroundStyle(Theme.muted)
                    .frame(maxWidth: .infinity, minHeight: 48)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.top, 8)
        }
        .sessionSheetChrome()
    }
}
