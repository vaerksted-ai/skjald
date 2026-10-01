import EventKit
import Tauri
import UIKit

struct EkEventsArgs: Decodable {
  let fromMs: Int64
  let toMs: Int64
  let limit: Int
}

struct EkStatusReply: Encodable {
  let state: String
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

struct EkEventsReply: Encodable {
  let events: [EkEvent]
}

/// iOS-only, read-only EventKit. Skjald never creates, changes or deletes an event.
///
/// Reads timed events from every calendar the person has on the device (iCloud, Exchange, Google,
/// Outlook...). Declined and cancelled events and all-day events are left out: none of them is a
/// meeting to be reminded of.
class EventKitPlugin: Plugin {
  private let store = EKEventStore()

  // MARK: Permission

  /// `not_determined` | `authorized` | `write_only` | `denied` | `restricted`.
  private func stateName() -> String {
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

  @objc public func status(_ invoke: Invoke) {
    invoke.resolve(EkStatusReply(state: stateName()))
  }

  @objc public func requestAccess(_ invoke: Invoke) {
    let done: (Bool, Error?) -> Void = { [weak self] _, _ in
      guard let self else { return }
      invoke.resolve(EkStatusReply(state: self.stateName()))
    }
    if #available(iOS 17.0, *) {
      store.requestFullAccessToEvents(completion: done)
    } else {
      store.requestAccess(to: .event, completion: done)
    }
  }

  // MARK: Events

  @objc public func events(_ invoke: Invoke) {
    guard let args = try? invoke.parseArgs(EkEventsArgs.self) else {
      invoke.reject("bad arguments")
      return
    }
    guard stateName() == "authorized" else {
      invoke.resolve(EkEventsReply(events: []))
      return
    }
    let start = Date(timeIntervalSince1970: Double(args.fromMs) / 1000)
    let end = Date(timeIntervalSince1970: Double(args.toMs) / 1000)
    let predicate = store.predicateForEvents(withStart: start, end: end, calendars: nil)
    let found = store.events(matching: predicate)
      .filter { event in
        !event.isAllDay && event.status != .canceled && !EventKitPlugin.declined(event)
      }
      .sorted { $0.startDate < $1.startDate }
      .prefix(max(0, args.limit))
    invoke.resolve(EkEventsReply(events: found.map(EventKitPlugin.describe)))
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

private func iso8601(_ date: Date) -> String {
  ISO8601DateFormatter().string(from: date)
}

@_cdecl("init_plugin_eventkit")
func initPlugin() -> Plugin {
  return EventKitPlugin()
}
