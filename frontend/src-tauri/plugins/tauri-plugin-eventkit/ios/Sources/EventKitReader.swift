import EventKit
import Foundation

struct EkCalendar: Encodable {
  let id: String
  let title: String
  let sourceTitle: String
  let kind: String
  let allowsWrites: Bool
}

struct EkEvent: Encodable {
  let id: String
  let summary: String
  let start: String
  let end: String
  let location: String?
  let meetingLink: String?
  let attendees: [String]
}

/// Read-only EventKit access, shared by the plugin's `events` command (webview) and the
/// background refresh task (no webview). Skjald never creates, changes or deletes an event.
///
/// Reads timed events from the calendars that count (`CalendarSelection`: subscribed and birthday
/// calendars are off unless the person turned them on). Declined, cancelled, all-day and free
/// events are left out: none of them is a meeting to be reminded of.
final class EventKitReader {
  let store = EKEventStore()

  /// `not_determined` | `authorized` | `write_only` | `denied` | `restricted`.
  func stateName() -> String {
    let status = EKEventStore.authorizationStatus(for: .event)
    if #available(iOS 17.0, *) {
      switch status {
      case .notDetermined: return "not_determined"
      case .restricted: return "restricted"
      case .denied: return "denied"
      case .fullAccess: return "authorized"
      case .writeOnly: return "write_only"
      @unknown default: return "denied"
      }
    }
    switch status {
    case .notDetermined: return "not_determined"
    case .restricted: return "restricted"
    case .denied: return "denied"
    default: return "authorized"
    }
  }

  func requestAccess(_ done: @escaping (Bool, Error?) -> Void) {
    if #available(iOS 17.0, *) {
      store.requestFullAccessToEvents(completion: done)
    } else {
      store.requestAccess(to: .event, completion: done)
    }
  }

  /// Every event calendar on the device. `included` is for Rust to fill in from the overrides.
  func calendars() -> [EkCalendar] {
    guard stateName() == "authorized" else { return [] }
    return store.calendars(for: .event).map(EventKitReader.describe)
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

  private static func describe(_ calendar: EKCalendar) -> EkCalendar {
    EkCalendar(
      id: calendar.calendarIdentifier,
      title: calendar.title,
      sourceTitle: calendar.source?.title ?? "",
      kind: kindName(calendar.type),
      allowsWrites: calendar.allowsContentModifications)
  }

  /// Timed, not-cancelled, not-declined, not-free events from the selected calendars overlapping
  /// [start, end], soonest first.
  func events(
    from start: Date, to end: Date, limit: Int, selection: CalendarSelection = .all
  ) -> [EkEvent] {
    guard stateName() == "authorized" else { return [] }
    let chosen = store.calendars(for: .event).filter {
      selection.isIncluded(id: $0.calendarIdentifier, kind: EventKitReader.kindName($0.type))
    }
    // `calendars: nil` would mean every calendar, so "none selected" must not reach it.
    guard !chosen.isEmpty else { return [] }
    let predicate = store.predicateForEvents(withStart: start, end: end, calendars: chosen)
    return store.events(matching: predicate)
      .filter { event in
        !event.isAllDay && event.status != .canceled && event.availability != .free
          && !EventKitReader.declined(event)
      }
      .sorted { $0.startDate < $1.startDate }
      .prefix(max(0, limit))
      .map(EventKitReader.describe)
  }

  private static func declined(_ event: EKEvent) -> Bool {
    event.attendees?.contains { $0.isCurrentUser && $0.participantStatus == .declined } ?? false
  }

  private static func describe(_ event: EKEvent) -> EkEvent {
    let others = (event.attendees ?? []).filter { !$0.isCurrentUser }
    let names: [String] = others.compactMap { person in
      if let name = person.name, !name.isEmpty { return name }
      // No display name: fall back to the mailto address's local part.
      let address = person.url.absoluteString.replacingOccurrences(of: "mailto:", with: "")
      return address.split(separator: "@").first.map(String.init)
    }
    let location = event.location?.trimmingCharacters(in: .whitespacesAndNewlines)
    return EkEvent(
      id: event.eventIdentifier ?? UUID().uuidString,
      summary: event.title ?? "",
      start: iso8601(event.startDate),
      end: iso8601(event.endDate),
      location: (location?.isEmpty ?? true) ? nil : location,
      meetingLink: meetingLink(in: [event.url?.absoluteString, event.location, event.notes]),
      attendees: names
    )
  }

  private static let linkPattern = try? NSRegularExpression(
    pattern: #"https?://[^\s<>"']*(zoom\.us|meet\.google\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com)[^\s<>"']*"#,
    options: [.caseInsensitive]
  )

  private static func meetingLink(in fields: [String?]) -> String? {
    for case let text? in fields {
      let range = NSRange(text.startIndex..., in: text)
      if let match = linkPattern?.firstMatch(in: text, options: [], range: range),
        let r = Range(match.range, in: text)
      {
        return String(text[r])
      }
    }
    return nil
  }
}

func iso8601(_ date: Date) -> String {
  ISO8601DateFormatter().string(from: date)
}
