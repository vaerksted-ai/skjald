import AppIntents
import Foundation
import UserNotifications
import WatchKit

/// Everything that means "start recording" from outside the app: the complication (a URL), the
/// Action button (an App Intent) and the Record button on the meeting reminder. They all land
/// here, and `ContentView` turns the request into the record flow (announce, consent, record).
final class Launcher: ObservableObject {
  static let shared = Launcher()
  private static let key = "launcher.startRequestedAt"

  /// Bumped on each request, so two requests in a row both fire.
  @Published private(set) var requests = 0

  /// A request made while the app was not running survives in defaults until the UI consumes it
  /// (an intent can run before any view exists).
  func request() {
    UserDefaults.standard.set(Date().timeIntervalSince1970, forKey: Self.key)
    DispatchQueue.main.async { self.requests += 1 }
  }

  /// True once per request, and only for a request made in the last minute: an old one is stale.
  func consume() -> Bool {
    let at = UserDefaults.standard.double(forKey: Self.key)
    UserDefaults.standard.removeObject(forKey: Self.key)
    return at > 0 && Date().timeIntervalSince1970 - at < 60
  }

  func handle(url: URL) {
    if url == SharedState.recordURL || url.host == "record" { request() }
  }
}

/// The Action button (Apple Watch Ultra) and Shortcuts: "Start recording". The app opens and
/// the request is picked up by the record flow, which asks to announce first if that is on.
struct StartRecordingIntent: AppIntent {
  static var title: LocalizedStringResource = "Start recording"
  static var description = IntentDescription("Starts recording a meeting on your wrist.")
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    Launcher.shared.request()
    return .result()
  }
}

struct SkjaldWatchShortcuts: AppShortcutsProvider {
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: StartRecordingIntent(),
      phrases: ["Start recording in \(.applicationName)", "Record with \(.applicationName)"],
      shortTitle: "Start recording",
      systemImageName: "waveform"
    )
  }
}

/// Notification categories of the phone's meeting reminder (`lib/calendarReminders.ts`): ids
/// and action ids must match it. iOS mirrors the reminder to the watch, and with this app
/// installed the watch draws Record and Not now from the categories registered here.
final class ReminderNotifications: NSObject, UNUserNotificationCenterDelegate {
  static let shared = ReminderNotifications()
  static let categories = ["meeting-reminder-call", "meeting-reminder-room"]
  static let record = "record"
  static let dismiss = "dismiss"

  func install() {
    let center = UNUserNotificationCenter.current()
    center.delegate = self
    center.setNotificationCategories(Set(Self.categories.map { id in
      UNNotificationCategory(
        identifier: id,
        actions: [
          UNNotificationAction(identifier: Self.record, title: WatchCopy.t("Record"), options: [.foreground]),
          UNNotificationAction(identifier: Self.dismiss, title: WatchCopy.t("Not now"), options: []),
        ],
        intentIdentifiers: [],
        options: []
      )
    }))
  }

  /// Shown only when the phone says "Show on Apple Watch" is on (Settings > Apple Watch).
  /// The phone has already checked that Meeting reminders and Calendar are on, and skipped
  /// events with a video link when In-person only is on; it never sends those at all.
  static func shouldShow(category: String, showReminders: Bool) -> Bool {
    !categories.contains(category) || showReminders
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    let show = Self.shouldShow(category: notification.request.content.categoryIdentifier, showReminders: Transfer.shared.context.showReminders)
    completionHandler(show ? [.banner, .sound] : [])
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    if response.actionIdentifier == Self.record { Launcher.shared.request() }
    completionHandler()
  }
}

/// Handoff for "Open on iPhone". The phone app continues the activity and opens the session.
enum HandoffActivity {
  static let type = "skjald.vaerksted.ai.open-session"
  static func offer(meetingId: String, title: String) {
    let activity = NSUserActivity(activityType: type)
    activity.title = title
    activity.userInfo = ["meetingId": meetingId]
    activity.isEligibleForHandoff = true
    activity.becomeCurrent()
    Self.current = activity
  }
  nonisolated(unsafe) private static var current: NSUserActivity?
}
