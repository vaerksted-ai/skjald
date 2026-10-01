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
}

struct PlannedReminder: Equatable {
  let id: Int
  var identifier: String { String(id) }
  let fireAt: Date
  let title: String
  let body: String
  let category: String
  let meetingLink: String?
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
      planned.append(
        PlannedReminder(id: id, fireAt: fireAt, title: c.title, body: c.body, category: c.category, meetingLink: event.meetingLink))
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
