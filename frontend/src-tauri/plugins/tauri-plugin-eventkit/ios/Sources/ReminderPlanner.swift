import Foundation

// Pure Swift port of the reminder planner in `frontend/src/lib/calendarReminders.ts`
// (`planReminders`, `reminderId`, `meetingReminderContent`). It has no Tauri, EventKit or
// UserNotifications dependency so `frontend/scripts/test-reminder-planner.sh` can compile and
// run it on the Mac. Keep it in step with the TypeScript: ids, copy, horizon and cap must be
// identical, because the webview scheduler and the background task share one pool of pending
// notifications, keyed by the same identifier, and must never schedule the same reminder twice.

/// What the webview writes to the shared store (`UserDefaults`, key `ReminderStore.key`) every
/// time it (re)schedules. Built by `buildReminderStorePayload` in calendarReminders.ts.
struct ReminderConfig: Codable, Equatable {
  var version: Int?
  /// Reminders are on (lead time chosen in Settings).
  var enabled: Bool?
  var leadMinutes: Int?
  /// Skjald is allowed to read the device's calendars (the Apple Calendar preference).
  var appleEnabled: Bool?
  var categoryCall: String?
  var categoryRoom: String?
  var titleNow: String?
  var titleOne: String?
  var titleMany: String?
  var bodyCall: String?
  var bodyRoom: String?
  /// Identifiers the webview scheduled for EventKit-sourced events on its last run.
  var eventKitIds: [Int]?
  /// Identifiers the webview scheduled for events from Google / Outlook (not readable natively).
  var otherIds: [Int]?
  /// Apple calendars that are off, and those on although their kind is off by default.
  /// `CalendarSelection` resolves any other calendar by its kind.
  var excludedCalendarIds: [String]?
  var includedCalendarIds: [String]?
}

/// Which calendars count. Mirrors `src/lib/appleCalendars.ts` and `eventkit.rs`: subscribed and
/// birthday calendars are off by default, everything else on, and an explicit choice (an entry in
/// `overrides`) always wins.
struct CalendarSelection: Equatable {
  /// `calendarIdentifier` -> the person's explicit choice.
  var overrides: [String: Bool] = [:]

  static let all = CalendarSelection()

  init(overrides: [String: Bool] = [:]) { self.overrides = overrides }

  /// From the background store's two id lists (off wins if an id is in both).
  init(excluded: [String], included: [String]) {
    for id in included { overrides[id] = true }
    for id in excluded { overrides[id] = false }
  }

  init(config: ReminderConfig) {
    self.init(excluded: config.excludedCalendarIds ?? [], included: config.includedCalendarIds ?? [])
  }

  /// `kind`: "local" | "caldav" | "exchange" | "subscription" | "birthday".
  static func defaultIncluded(kind: String) -> Bool { kind != "subscription" && kind != "birthday" }

  func isIncluded(id: String, kind: String) -> Bool {
    overrides[id] ?? CalendarSelection.defaultIncluded(kind: kind)
  }
}

enum ReminderStore {
  static let key = "skjald.reminders.config"
  /// Identifiers (as strings) of the notifications the background task itself scheduled.
  static let nativeOwnedKey = "skjald.reminders.nativeOwned"
  static let lastRefreshKey = "skjald.reminders.lastRefresh"
}

struct ReminderEvent: Equatable {
  let summary: String
  let start: Date
  /// `nil` for events with no video link on the invite - the "record the room" case.
  let meetingLink: String?
  /// `EKEvent.eventIdentifier`; with `source`, what Record links the session to. Optional so an
  /// event without one still gets a reminder (and a title for Record).
  var id: String? = nil
  /// Always "apple" here: this task reads only EventKit.
  var source: String? = nil
  /// The other attendees' names (capped when the notification's extra data is built).
  var attendees: [String] = []
}

/// The notification's extra data, a port of `buildReminderExtra` in `reminderRecordTarget.ts`:
/// `meetingLink` (as before) plus what Record needs to know which meeting it is for. Every value is
/// a string because the notification plugin's `extra` is `[String: String]`; `attendees` is a
/// JSON-encoded array. Keep the caps and keys identical to the TypeScript.
enum ReminderExtra {
  static let maxAttendees = 8
  static let nameMax = 40
  static let titleMax = 120
  static let sources: Set<String> = ["apple", "google", "microsoft"]

  /// Cuts to `max` unicode scalars, as the TypeScript cuts to `max` code points.
  static func clip(_ text: String, _ max: Int) -> String {
    let scalars = text.unicodeScalars
    return scalars.count <= max ? text : String(String.UnicodeScalarView(scalars.prefix(max)))
  }

  static func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

  static func capAttendees(_ names: [String]) -> [String] {
    var kept: [String] = []
    for raw in names {
      let name = trimmed(clip(trimmed(raw), nameMax))
      if name.isEmpty { continue }
      kept.append(name)
      if kept.count >= maxAttendees { break }
    }
    return kept
  }

  static func isoWholeSeconds(_ date: Date) -> String {
    ISO8601DateFormatter().string(from: Date(timeIntervalSince1970: date.timeIntervalSince1970.rounded(.down)))
  }

  static func build(
    meetingLink: String?, id: String?, source: String?, title: String, start: Date, attendees: [String]
  ) -> [String: String] {
    var extra: [String: String] = ["meetingLink": meetingLink ?? ""]
    let eventId = trimmed(id ?? "")
    if !eventId.isEmpty, let source, sources.contains(source) {
      extra["eventId"] = eventId
      extra["source"] = source
    }
    extra["title"] = clip(trimmed(title), titleMax)
    extra["start"] = isoWholeSeconds(start)
    let data = (try? JSONSerialization.data(withJSONObject: capAttendees(attendees), options: [.withoutEscapingSlashes])) ?? Data("[]".utf8)
    extra["attendees"] = String(data: data, encoding: .utf8) ?? "[]"
    return extra
  }
}

struct PlannedReminder: Equatable {
  let id: Int
  var identifier: String { String(id) }
  let fireAt: Date
  let title: String
  let body: String
  let category: String
  let meetingLink: String?
  /// The notification's extra data (`ReminderExtra`).
  let extra: [String: String]
}

enum ReminderPlanner {
  /// Same constants as the TypeScript.
  static let horizon: TimeInterval = 48 * 60 * 60
  static let maxScheduled = 60
  static let pastBuffer: TimeInterval = 10
  /// `FETCH_LIMIT` in calendarReminders.ts: how many events (soonest first) are considered.
  static let fetchLimit = 20

  static let defaultCategoryCall = "meeting-reminder-call"
  static let defaultCategoryRoom = "meeting-reminder-room"
  static let defaultBodyCall = "{platform} call. Skjald records the room, not the call audio."
  static let defaultBodyRoom = "No link on the invite, so record the room from here."

  /// A deterministic 31-bit id from (event start in whole seconds, lead). FNV-1a over the UTF-16
  /// units of "<seconds>:<lead>", exactly like `reminderId` (`Math.imul`, then `>>> 1`).
  static func reminderId(startSeconds: Int64, minutesBefore: Int) -> Int {
    var hash: UInt32 = 0x811c9dc5
    for unit in "\(startSeconds):\(minutesBefore)".utf16 {
      hash ^= UInt32(unit)
      hash = hash &* 0x01000193
    }
    return Int(hash >> 1)
  }

  /// The webview sees event times as ISO 8601 strings without fractions (the plugin formats them
  /// that way), so whole seconds is what its ids are made from.
  static func wholeSeconds(_ date: Date) -> Int64 {
    Int64(date.timeIntervalSince1970.rounded(.down))
  }

  static func platformLabel(_ link: String) -> String {
    if link.contains("zoom.us") { return "Zoom" }
    if link.contains("meet.google.com") { return "Google Meet" }
    if link.contains("teams.microsoft.com") || link.contains("teams.live.com") { return "Microsoft Teams" }
    return "Video call"
  }

  /// "Standup starts in 5 minutes" / "... 1 minute" / "Standup starts now". The templates come
  /// from the webview (`{title}`, `{n}`); the defaults are the TypeScript's own copy.
  static func title(_ summary: String, minutesBefore: Int, config: ReminderConfig) -> String {
    let template: String
    if minutesBefore == 0 {
      template = config.titleNow ?? "{title} starts now"
    } else if minutesBefore == 1 {
      template = config.titleOne ?? "{title} starts in {n} minute"
    } else {
      template = config.titleMany ?? "{title} starts in {n} minutes"
    }
    // `{n}` first: a title may itself contain "{n}".
    return template.replacingOccurrences(of: "{n}", with: String(minutesBefore))
      .replacingOccurrences(of: "{title}", with: summary)
  }

  static func content(summary: String, minutesBefore: Int, meetingLink: String?, config: ReminderConfig)
    -> (title: String, body: String, category: String)
  {
    let title = title(summary, minutesBefore: minutesBefore, config: config)
    if let link = meetingLink, !link.isEmpty {
      let body = (config.bodyCall ?? defaultBodyCall).replacingOccurrences(of: "{platform}", with: platformLabel(link))
      return (title, body, config.categoryCall ?? defaultCategoryCall)
    }
    return (title, config.bodyRoom ?? defaultBodyRoom, config.categoryRoom ?? defaultCategoryRoom)
  }

  /// One reminder per event at the lead time, for events starting within the horizon, soonest
  /// first, capped. Mirrors `planReminders`. An empty-string link counts as no link, as in JS.
  static func plan(
    events: [ReminderEvent], leadMinutes: Int, now: Date, config: ReminderConfig,
    horizon: TimeInterval = ReminderPlanner.horizon, cap: Int = ReminderPlanner.maxScheduled
  ) -> [PlannedReminder] {
    var planned: [PlannedReminder] = []
    var seen = Set<Int>()
    for event in events {
      let startSeconds = wholeSeconds(event.start)
      let fireAt = Date(timeIntervalSince1970: Double(startSeconds) - Double(leadMinutes) * 60)
      if fireAt.timeIntervalSince(now) <= pastBuffer { continue }
      if fireAt.timeIntervalSince(now) > horizon { continue }
      let id = reminderId(startSeconds: startSeconds, minutesBefore: leadMinutes)
      if seen.contains(id) { continue }
      seen.insert(id)
      let c = content(summary: event.summary, minutesBefore: leadMinutes, meetingLink: event.meetingLink, config: config)
      let extra = ReminderExtra.build(
        meetingLink: event.meetingLink, id: event.id, source: event.source, title: event.summary,
        start: Date(timeIntervalSince1970: Double(startSeconds)), attendees: event.attendees)
      planned.append(
        PlannedReminder(
          id: id, fireAt: fireAt, title: c.title, body: c.body, category: c.category, meetingLink: event.meetingLink,
          extra: extra))
    }
    // Stable sort (JS's is): ties keep input order.
    let sorted = planned.enumerated().sorted {
      $0.element.fireAt != $1.element.fireAt ? $0.element.fireAt < $1.element.fireAt : $0.offset < $1.offset
    }.map { $0.element }
    return Array(sorted.prefix(cap))
  }
}

/// What the background task adds and cancels, given what the task wants (`desired`, EventKit
/// events only) and what is pending.
///
/// OWNERSHIP - why the task cannot simply cancel "everything not desired" the way the webview
/// scheduler does. The webview sees Apple, Google and Outlook events; this task can only see
/// EventKit. A pending reminder for a Google event is therefore "not desired" from here, and
/// cancelling it would be wrong. Identifiers carry no source (they are the plugin's bare ids),
/// so the source is tracked on the side:
///   - `owned`: ids this task scheduled itself, plus `eventKitIds`, the ids the webview reported
///     as EventKit-sourced on its last run. Only these may be cancelled here.
///   - `otherIds`: ids the webview reported from Google / Outlook. Never cancelled here, even
///     if the same id is also in `owned` (the same meeting on two calendars).
/// Anything pending that is in neither set (an unrelated notification, or a reminder from a
/// source that appeared after the webview's last run) is left alone.
/// The webview scheduler has the full view and cancels any stale pending reminder itself.
struct ReminderDiff: Equatable {
  var toAdd: [PlannedReminder]
  var toCancel: [String]
}

enum ReminderSync {
  static func diff(
    desired: [PlannedReminder], pendingIds: Set<String>, owned: Set<String>, eventKitIds: Set<String>, otherIds: Set<String>
  ) -> ReminderDiff {
    let desiredIds = Set(desired.map { $0.identifier })
    let cancellable = owned.union(eventKitIds).subtracting(otherIds)
    let toCancel = pendingIds.filter { cancellable.contains($0) && !desiredIds.contains($0) }.sorted()
    let toAdd = desired.filter { !pendingIds.contains($0.identifier) }
    return ReminderDiff(toAdd: toAdd, toCancel: toCancel)
  }

  /// The ids to remember as this task's own afterwards: still-pending owned ones plus the new.
  static func nextOwned(owned: Set<String>, diff: ReminderDiff, pendingIds: Set<String>) -> Set<String> {
    let kept = owned.intersection(pendingIds).subtracting(diff.toCancel)
    return kept.union(diff.toAdd.map { $0.identifier })
  }
}

// The meeting-reminder Record that launched the app, kept for the webview (pure Foundation so
// the logic test can compile it).
struct EkPendingAction: Encodable {
  let actionId: String
  /// The notification's extra data (`ReminderExtra`).
  let extra: [String: String]
  /// Seconds since 1970 when the person tapped.
  let at: Double
}

enum PendingReminderAction {
  /// Written by the vendored notification plugin's `NotificationHandler.didReceive`.
  static let key = "skjald.reminders.pendingAction"

  static func take() -> EkPendingAction? {
    let defaults = UserDefaults.standard
    guard let raw = defaults.dictionary(forKey: key) else { return nil }
    defaults.removeObject(forKey: key)
    return parse(raw)
  }

  /// Pure: the stored dictionary as an action, or nil if it is not one.
  static func parse(_ raw: [String: Any]) -> EkPendingAction? {
    guard let actionId = raw["actionId"] as? String, !actionId.isEmpty, let at = raw["at"] as? Double else { return nil }
    var extra: [String: String] = [:]
    for (k, v) in (raw["extra"] as? [String: Any]) ?? [:] {
      if let s = v as? String { extra[k] = s }
    }
    return EkPendingAction(actionId: actionId, extra: extra, at: at)
  }
}
