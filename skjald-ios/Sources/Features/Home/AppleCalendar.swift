import EventKit
import Foundation

/// Which Apple calendars count. Mirrors `src/lib/appleCalendars.ts`, `eventkit.rs` and the Tauri
/// plugin's Swift `CalendarSelection`: subscribed and birthday calendars are off by default,
/// everything else is on, and an explicit choice always wins.
struct AppleCalendarSelection: Equatable {
    /// `calendarIdentifier` -> the person's explicit choice.
    var overrides: [String: Bool] = [:]

    static func defaultIncluded(kind: String) -> Bool { kind != "subscription" && kind != "birthday" }
    func isIncluded(id: String, kind: String) -> Bool { overrides[id] ?? Self.defaultIncluded(kind: kind) }
}

/// The two Apple-calendar preferences the web keeps in the core's app preferences
/// (`apple_calendar_enabled`, `apple_calendar_overrides`). Until the settings workstream moves them
/// into the core they live in UserDefaults under the same names; Settings > Calendars writes here.
enum AppleCalendarPreferences {
    static let enabledKey = "skjald.apple_calendar_enabled"
    static let overridesKey = "skjald.apple_calendar_overrides"
    static let calendarOffDismissedKey = "skjald.home.calendarOffDismissed"
    /// "Not now" on the weak-phone Cloud trial card; the card never returns on this device.
    static let trialCardDismissedKey = "skjald.home.trialCardDismissed"

    /// Whether Skjald uses the device's calendars (a preference; the permission itself is iOS's).
    static var enabled: Bool {
        get { UserDefaults.standard.object(forKey: enabledKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: enabledKey) }
    }

    /// The core is where Settings saves both choices; the readers below are synchronous, so they read this copy.
    /// Call it whenever a core is at hand (Settings after a change, Home before it reads events).
    static func mirror(from core: SkjaldCore) {
        enabled = core.appleCalendarEnabled()
        let map = Dictionary(core.appleCalendarOverrides().map { ($0.id, $0.included) }, uniquingKeysWith: { _, last in last })
        if let data = try? JSONEncoder().encode(map) { UserDefaults.standard.set(data, forKey: overridesKey) }
    }

    static var selection: AppleCalendarSelection {
        guard let data = UserDefaults.standard.data(forKey: overridesKey),
              let map = try? JSONDecoder().decode([String: Bool].self, from: data) else { return AppleCalendarSelection() }
        return AppleCalendarSelection(overrides: map)
    }
}

/// Read-only EventKit access (a port of the Tauri plugin's `EventKitReader`): Skjald never
/// creates, changes or deletes an event. Reads timed events from the calendars that count; declined,
/// cancelled, all-day and free events are left out - none of them is a meeting to be reminded of.
final class AppleCalendarReader {
    enum State { case notDetermined, authorized, writeOnly, denied, restricted }

    private let store = EKEventStore()

    var state: State {
        let status = EKEventStore.authorizationStatus(for: .event)
        if #available(iOS 17.0, *) {
            switch status {
            case .notDetermined: return .notDetermined
            case .restricted: return .restricted
            case .denied: return .denied
            case .fullAccess: return .authorized
            case .writeOnly: return .writeOnly
            @unknown default: return .denied
            }
        }
        switch status {
        case .notDetermined: return .notDetermined
        case .restricted: return .restricted
        case .denied: return .denied
        default: return .authorized
        }
    }

    /// Skjald may read the calendars: permitted by iOS and not switched off here
    /// (`appleCalendarConnected`).
    var connected: Bool { state == .authorized && AppleCalendarPreferences.enabled }

    /// Asks iOS for access if it has not been asked, and turns the use on.
    func requestAccess() async -> Bool {
        let granted: Bool
        if #available(iOS 17.0, *) {
            granted = (try? await store.requestFullAccessToEvents()) ?? false
        } else {
            granted = await withCheckedContinuation { cont in
                store.requestAccess(to: .event) { ok, _ in cont.resume(returning: ok) }
            }
        }
        if granted { AppleCalendarPreferences.enabled = true }
        return granted
    }

    private static func kindName(_ type: EKCalendarType) -> String {
        switch type {
        case .local: return "local"
        case .calDAV: return "caldav"
        case .exchange: return "exchange"
        case .subscription: return "subscription"
        case .birthday: return "birthday"
        @unknown default: return "local"
        }
    }

    /// Events starting in [start, end], soonest first, mapped to `UpcomingEvent`.
    func events(from start: Date, to end: Date, limit: Int) -> [UpcomingEvent] {
        guard connected else { return [] }
        let selection = AppleCalendarPreferences.selection
        let chosen = store.calendars(for: .event).filter {
            selection.isIncluded(id: $0.calendarIdentifier, kind: Self.kindName($0.type))
        }
        // `calendars: nil` would mean every calendar, so "none selected" must not reach it.
        guard !chosen.isEmpty else { return [] }
        let predicate = store.predicateForEvents(withStart: start, end: end, calendars: chosen)
        return store.events(matching: predicate)
            .filter { !$0.isAllDay && $0.status != .canceled && $0.availability != .free && !Self.declined($0) }
            .sorted { $0.startDate < $1.startDate }
            .prefix(max(0, limit))
            .enumerated()
            .map { index, event in Self.describe(event, index: index) }
    }

    private static func declined(_ event: EKEvent) -> Bool {
        event.attendees?.contains { $0.isCurrentUser && $0.participantStatus == .declined } ?? false
    }

    private static func describe(_ event: EKEvent, index: Int) -> UpcomingEvent {
        let others = (event.attendees ?? []).filter { !$0.isCurrentUser }
        let names: [String] = others.compactMap { person in
            if let name = person.name, !name.isEmpty { return name }
            // No display name: fall back to the mailto address's local part.
            let address = person.url.absoluteString.replacingOccurrences(of: "mailto:", with: "")
            return address.split(separator: "@").first.map(String.init)
        }
        let id = event.eventIdentifier ?? UUID().uuidString
        return UpcomingEvent(
            id: id,
            key: "\(Int(event.startDate.timeIntervalSince1970 * 1000))-\(index)",
            title: event.title ?? "",
            start: event.startDate,
            source: "apple",
            attendees: names,
            meetingLink: meetingLink(in: [event.url?.absoluteString, event.location, event.notes]),
            end: event.endDate
        )
    }

    private static let linkPattern = try? NSRegularExpression(
        pattern: #"https?://[^\s<>"']*(zoom\.us|meet\.google\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com)[^\s<>"']*"#,
        options: [.caseInsensitive])

    private static func meetingLink(in fields: [String?]) -> String? {
        for case let text? in fields {
            let range = NSRange(text.startIndex..., in: text)
            if let match = linkPattern?.firstMatch(in: text, options: [], range: range), let r = Range(match.range, in: text) {
                return String(text[r])
            }
        }
        return nil
    }
}
