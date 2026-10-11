import UIKit
import UserNotifications

/// "Skjald is ready to write up meetings.": the local notification for a speech model that finished while the
/// app was behind another app or the lock screen. In front, Home's card going away says it already.
///
/// Notifications are not asked for during first run. Here, with no answer yet, the provisional kind is requested:
/// it needs no prompt and delivers quietly to Notification Centre. If the person has refused notifications, the
/// notice is dropped, which is the right outcome.
@MainActor
enum ModelReadyNotice {
    static let identifier = "model-ready"
    static let title = "Skjald is ready to write up meetings."

    static func postIfInBackground() async {
        guard UIApplication.shared.applicationState != .active else { return }
        let center = UNUserNotificationCenter.current()
        if await center.notificationSettings().authorizationStatus == .notDetermined {
            _ = try? await center.requestAuthorization(options: [.alert, .sound, .provisional])
        }
        guard await SystemNotifications.allowed() else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.sound = .default
        content.userInfo = ["kind": "model_ready"]
        do { try await center.add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil)) }
        catch { NSLog("[ModelReadyNotice] could not post: \(error)") }
    }
}
