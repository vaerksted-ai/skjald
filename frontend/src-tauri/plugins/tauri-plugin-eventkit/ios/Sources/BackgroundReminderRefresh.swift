import BackgroundTasks
import EventKit
import Foundation
import UIKit
import UserNotifications

/// Background refresh of the meeting reminders, with no webview.
///
/// WHAT THIS IS, HONESTLY: a `BGAppRefreshTask`. iOS decides if and when it runs - typically a
/// few times a day for an app the person opens regularly, rarely or never for one they do not,
/// and not at all with Low Power Mode, Background App Refresh off, or the app force-quit. We
/// only ask for "no earlier than ~2 hours". `EKEventStoreChanged` does NOT wake a suspended
/// app, so an event added while Skjald is closed gets its reminder at the next background run
/// or the next open, whichever comes first. This narrows the gap; it does not close it.
///
/// WHAT IT DOES: reads the next 14 days of EventKit events exactly like the webview does,
/// plans reminders with the same planner (`ReminderPlanner`, a port of `planReminders`), and
/// adds / cancels `UNUserNotificationCenter` requests with the same identifiers as the webview
/// scheduler (`String(id)`), so the two never duplicate. Google / Outlook events cannot be
/// fetched here (their OAuth lives in the Rust core), so only EventKit-sourced reminders are
/// ever cancelled - see `ReminderSync`.
///
/// REGISTRATION: `BGTaskScheduler.register` must run before the app finishes launching, which is
/// earlier than any Tauri plugin loads. `gen/apple/Sources/skjald/main.mm` calls `register`
/// by name (`NSClassFromString`) before `ffi::start_app()`. The plugin references this class in
/// `EventKitPlugin` so the static library keeps it.
@objc(SkjaldBackgroundRefresh)
public final class SkjaldBackgroundRefresh: NSObject {
  /// Must be listed in Info.plist `BGTaskSchedulerPermittedIdentifiers` (frontend/src-tauri/Info.plist).
  @objc public static let taskIdentifier = "skjald.vaerksted.ai.refresh"
  /// Earliest next run. iOS may run it much later; it never runs earlier.
  private static let refreshInterval: TimeInterval = 2 * 60 * 60

  private static var registered = false
  private static let lock = NSLock()

  /// Called from main.mm before `UIApplicationMain`. Safe to call twice.
  @objc public static func register() {
    lock.lock()
    defer { lock.unlock() }
    if registered { return }
    registered = true
    let ok = BGTaskScheduler.shared.register(forTaskWithIdentifier: taskIdentifier, using: nil) { task in
      guard let task = task as? BGAppRefreshTask else {
        task.setTaskCompleted(success: false)
        return
      }
      handle(task)
    }
    if !ok { NSLog("[reminders] BGTaskScheduler.register refused \(taskIdentifier)") }
    // Entering the background is the best moment to ask for the next run.
    NotificationCenter.default.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil
    ) { _ in scheduleNext() }
  }

  /// Asks iOS for a run no earlier than ~2 h from now, if reminders are on. Replaces a pending
  /// request. With reminders off (or never configured) the request is cancelled instead.
  @objc public static func scheduleNext() {
    guard let config = loadConfig(), config.enabled == true else {
      BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: taskIdentifier)
      return
    }
    let request = BGAppRefreshTaskRequest(identifier: taskIdentifier)
    request.earliestBeginDate = Date(timeIntervalSinceNow: refreshInterval)
    do {
      try BGTaskScheduler.shared.submit(request)
    } catch {
      // Expected on the Simulator, with Background App Refresh off, or when too many are pending.
      NSLog("[reminders] could not schedule background refresh: \(error)")
    }
  }

  private static func handle(_ task: BGAppRefreshTask) {
    scheduleNext()  // chain the next one first, so a crash or expiry does not end the series
    var expired = false
    task.expirationHandler = { expired = true }
    DispatchQueue.global(qos: .utility).async {
      let ok = refresh(now: Date(), isExpired: { expired })
      task.setTaskCompleted(success: ok)
    }
  }

  static func loadConfig() -> ReminderConfig? {
    guard let json = UserDefaults.standard.string(forKey: ReminderStore.key),
      let data = json.data(using: .utf8)
    else { return nil }
    return try? JSONDecoder().decode(ReminderConfig.self, from: data)
  }

  /// One refresh. Returns false when it could not do its job (no permission, nothing configured
  /// is not a failure). Blocking: runs on a background queue.
  @discardableResult
  static func refresh(now: Date, isExpired: () -> Bool) -> Bool {
    let defaults = UserDefaults.standard
    func note(_ result: String) {
      defaults.set("\(iso8601(now)) \(result)", forKey: ReminderStore.lastRefreshKey)
    }
    guard let config = loadConfig(), config.enabled == true, let lead = config.leadMinutes else {
      note("skipped: reminders off or not configured")
      return true
    }
    let center = UNUserNotificationCenter.current()
    let owned = Set(defaults.stringArray(forKey: ReminderStore.nativeOwnedKey) ?? [])
    let eventKitIds = Set((config.eventKitIds ?? []).map(String.init))
    let otherIds = Set((config.otherIds ?? []).map(String.init))

    // Notification permission: without it nothing can be scheduled.
    let settings = blockingSettings(center)
    guard settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional
      || settings.authorizationStatus == .ephemeral
    else {
      note("skipped: notifications not allowed")
      return true
    }

    // Apple Calendar: same conditions as the webview's `eventkit_upcoming_events`.
    let reader = EventKitReader()
    var desired: [PlannedReminder] = []
    if config.appleEnabled != false {
      guard reader.stateName() == "authorized" else {
        note("skipped: calendar not authorized")
        return false
      }
      // Same window and limit as the webview (14 days, 20 soonest, drop what already ended).
      let end = now.addingTimeInterval(14 * 24 * 60 * 60)
      let formatter = ISO8601DateFormatter()
      let events = reader.events(
        from: now, to: end, limit: ReminderPlanner.fetchLimit, selection: CalendarSelection(config: config)).compactMap { e -> ReminderEvent? in
        guard let start = formatter.date(from: e.start), let finish = formatter.date(from: e.end), finish > now else { return nil }
        return ReminderEvent(
          summary: e.summary, start: start, meetingLink: e.meetingLink, id: e.id, source: "apple", attendees: e.attendees)
      }
      desired = ReminderPlanner.plan(events: events, leadMinutes: lead, now: now, config: config)
    }
    if isExpired() { note("expired before scheduling"); return false }

    let pendingIds = Set(blockingPending(center).map { $0.identifier })
    let diff = ReminderSync.diff(
      desired: desired, pendingIds: pendingIds, owned: owned, eventKitIds: eventKitIds, otherIds: otherIds)
    if !diff.toCancel.isEmpty { center.removePendingNotificationRequests(withIdentifiers: diff.toCancel) }
    var added: [PlannedReminder] = []
    for reminder in diff.toAdd {
      if isExpired() { break }
      let interval = reminder.fireAt.timeIntervalSince(now)
      if interval <= 1 { continue }
      // Same shape the notification plugin builds: bare id, category, `__EXTRA__` (all strings:
      // `meetingLink` and the record target, see `ReminderExtra`).
      let content = UNMutableNotificationContent()
      content.title = reminder.title
      content.body = reminder.body
      content.categoryIdentifier = reminder.category
      content.userInfo = ["__EXTRA__": reminder.extra]
      let request = UNNotificationRequest(
        identifier: reminder.identifier, content: content,
        trigger: UNTimeIntervalNotificationTrigger(timeInterval: interval, repeats: false))
      if blockingAdd(center, request) { added.append(reminder) }
    }
    let applied = ReminderDiff(toAdd: added, toCancel: diff.toCancel)
    defaults.set(
      Array(ReminderSync.nextOwned(owned: owned, diff: applied, pendingIds: pendingIds)).sorted(),
      forKey: ReminderStore.nativeOwnedKey)
    note("added \(added.count), cancelled \(diff.toCancel.count), planned \(desired.count)")
    return true
  }

  // MARK: Blocking wrappers (this runs on a background queue, never the main thread)

  private static func blockingSettings(_ center: UNUserNotificationCenter) -> UNNotificationSettings {
    let semaphore = DispatchSemaphore(value: 0)
    var result: UNNotificationSettings!
    center.getNotificationSettings { result = $0; semaphore.signal() }
    semaphore.wait()
    return result
  }

  private static func blockingPending(_ center: UNUserNotificationCenter) -> [UNNotificationRequest] {
    let semaphore = DispatchSemaphore(value: 0)
    var result: [UNNotificationRequest] = []
    center.getPendingNotificationRequests { result = $0; semaphore.signal() }
    semaphore.wait()
    return result
  }

  private static func blockingAdd(_ center: UNUserNotificationCenter, _ request: UNNotificationRequest) -> Bool {
    let semaphore = DispatchSemaphore(value: 0)
    var ok = true
    center.add(request) { error in
      if let error { NSLog("[reminders] add failed: \(error)"); ok = false }
      semaphore.signal()
    }
    semaphore.wait()
    return ok
  }
}
