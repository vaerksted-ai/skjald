import Foundation
import Tauri

struct EkEventsArgs: Decodable {
  let fromMs: Int64
  let toMs: Int64
  let limit: Int
  /// The person's explicit calendar choices (`calendarIdentifier` -> on/off).
  let overrides: [String: Bool]?
}

struct EkCalendarsReply: Encodable {
  let calendars: [EkCalendar]
}

struct EkStatusReply: Encodable {
  let state: String
}

struct EkEventsReply: Encodable {
  let events: [EkEvent]
}

struct EkReminderConfigArgs: Decodable {
  /// The webview's `buildReminderStorePayload`, as JSON text (stored verbatim).
  let json: String
}

struct EkOk: Encodable {
  let ok: Bool
}

struct EkPendingActionReply: Encodable {
  let action: EkPendingAction?
}

/// iOS-only, read-only EventKit. Skjald never creates, changes or deletes an event. The reading
/// itself is `EventKitReader`, shared with the background reminder refresh.
class EventKitPlugin: Plugin {
  private let reader = EventKitReader()

  @objc public func status(_ invoke: Invoke) {
    invoke.resolve(EkStatusReply(state: reader.stateName()))
  }

  @objc public func requestAccess(_ invoke: Invoke) {
    reader.requestAccess { [weak self] _, _ in
      guard let self else { return }
      invoke.resolve(EkStatusReply(state: self.reader.stateName()))
    }
  }

  @objc public func events(_ invoke: Invoke) {
    guard let args = try? invoke.parseArgs(EkEventsArgs.self) else {
      invoke.reject("bad arguments")
      return
    }
    let start = Date(timeIntervalSince1970: Double(args.fromMs) / 1000)
    let end = Date(timeIntervalSince1970: Double(args.toMs) / 1000)
    let selection = CalendarSelection(overrides: args.overrides ?? [:])
    invoke.resolve(
      EkEventsReply(events: reader.events(from: start, to: end, limit: args.limit, selection: selection)))
  }

  @objc public func calendars(_ invoke: Invoke) {
    invoke.resolve(EkCalendarsReply(calendars: reader.calendars()))
  }

  /// Hands the background refresh what it needs without a webview: lead time, on/off, the
  /// category ids and copy, and which reminder ids came from which source. Called by the
  /// webview whenever it (re)schedules. Also (re)asks iOS for the next background run.
  @objc public func setReminderConfig(_ invoke: Invoke) {
    guard let args = try? invoke.parseArgs(EkReminderConfigArgs.self),
      let data = args.json.data(using: .utf8),
      (try? JSONDecoder().decode(ReminderConfig.self, from: data)) != nil
    else {
      invoke.reject("bad reminder config")
      return
    }
    UserDefaults.standard.set(args.json, forKey: ReminderStore.key)
    // Naming the class here also keeps it linked into the static library for main.mm's
    // by-name lookup.
    SkjaldBackgroundRefresh.scheduleNext()
    invoke.resolve(EkOk(ok: true))
  }

  /// The meeting-reminder Record the person last tapped, handed over once. The notification
  /// plugin delivers a tapped action only to a registered JS listener, so a tap that launches the
  /// app cold would be lost; the vendored plugin also writes it to `UserDefaults`
  /// (`PendingReminderAction.key`) and the webview collects it here once it is up.
  @objc public func takePendingReminderAction(_ invoke: Invoke) {
    invoke.resolve(EkPendingActionReply(action: PendingReminderAction.take()))
  }
}

@_cdecl("init_plugin_eventkit")
func initPlugin() -> Plugin {
  return EventKitPlugin()
}
