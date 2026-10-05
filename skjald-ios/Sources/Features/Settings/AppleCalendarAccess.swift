import EventKit
import Foundation

/// Apple Calendar through EventKit, for Settings > Meetings: the permission and the list of the device's
/// calendars. Read-only, no sign-in. Which calendars count is the person's choice, kept by the core
/// (`apple_calendar_overrides` in the app preferences) so Home's Today list and the reminders read the same
/// choice; a calendar with no choice follows its kind (`calendar_included`: subscribed and birthday calendars are off).
/// Port of tauri-plugin-eventkit's `EventKitReader.stateName/requestAccess/calendars`.
@MainActor
final class AppleCalendarAccess {
    static let shared = AppleCalendarAccess()

    enum State: String {
        case notDetermined = "not_determined"
        case authorized
        case writeOnly = "write_only"
        case denied
        case restricted
    }

    struct CalendarInfo: Identifiable, Hashable {
        /// `EKCalendar.calendarIdentifier`.
        let id: String
        let title: String
        /// The account the calendar belongs to ("iCloud", "Gmail"); empty when EventKit gives none.
        let sourceTitle: String
        /// "local", "caldav", "exchange", "subscription" or "birthday".
        let kind: String
        /// Effective: the override if there is one, else the kind's default.
        var included: Bool
    }

    private let store = EKEventStore()

    func status() async -> State {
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

    /// Asks iOS for access if it has not been asked.
    func request() async throws -> State {
        let current = await status()
        guard current == .notDetermined else { return current }
        if #available(iOS 17.0, *) {
            _ = try await store.requestFullAccessToEvents()
        } else {
            _ = try await store.requestAccess(to: .event)
        }
        return await status()
    }

    static func kindName(_ type: EKCalendarType) -> String {
        switch type {
        case .local: return "local"
        case .calDAV: return "caldav"
        case .exchange: return "exchange"
        case .subscription: return "subscription"
        case .birthday: return "birthday"
        @unknown default: return "local"
        }
    }

    /// Every event calendar on the device, `included` left true for the caller to resolve against the overrides.
    func calendars() async -> [CalendarInfo] {
        guard await status() == .authorized else { return [] }
        return store.calendars(for: .event).map {
            CalendarInfo(id: $0.calendarIdentifier, title: $0.title, sourceTitle: $0.source?.title ?? "",
                         kind: Self.kindName($0.type), included: true)
        }
    }

    /// Groups by account, accounts and calendars alphabetical, the unnamed account last.
    static func group(_ calendars: [CalendarInfo]) -> [(source: String, calendars: [CalendarInfo])] {
        var groups: [String: [CalendarInfo]] = [:]
        for calendar in calendars {
            let source = calendar.sourceTitle.trimmingCharacters(in: .whitespaces)
            groups[source.isEmpty ? SettingsCopy.unknownSource : source, default: []].append(calendar)
        }
        func byName(_ a: String, _ b: String) -> Bool { a.compare(b, options: .caseInsensitive) == .orderedAscending }
        return groups
            .sorted { a, b in
                if a.key == SettingsCopy.unknownSource { return false }
                if b.key == SettingsCopy.unknownSource { return true }
                return byName(a.key, b.key)
            }
            .map { (source: $0.key, calendars: $0.value.sorted { byName($0.title, $1.title) }) }
    }
}
