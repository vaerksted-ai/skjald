// Copyright 2019-2023 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

import Tauri
import UserNotifications

public class NotificationHandler: NSObject, NotificationHandlerProtocol {

  public weak var plugin: Plugin?

  private var notificationsMap = [String: Notification]()

  internal func saveNotification(_ key: String, _ notification: Notification) {
    notificationsMap.updateValue(notification, forKey: key)
  }

  public func requestPermissions(with completion: ((Bool, Error?) -> Void)? = nil) {
    let center = UNUserNotificationCenter.current()
    center.requestAuthorization(options: [.badge, .alert, .sound]) { (granted, error) in
      completion?(granted, error)
    }
  }

  public func checkPermissions(with completion: ((UNAuthorizationStatus) -> Void)? = nil) {
    let center = UNUserNotificationCenter.current()
    center.getNotificationSettings { settings in
      completion?(settings.authorizationStatus)
    }
  }

  public func willPresent(notification: UNNotification) -> UNNotificationPresentationOptions {
    let notificationData = toActiveNotification(notification.request)
    try? self.plugin?.trigger("notification", data: notificationData)

    if let options = notificationsMap[notification.request.identifier] {
      if options.silent ?? false {
        return UNNotificationPresentationOptions.init(rawValue: 0)
      }
    }

    return [
      .badge,
      .sound,
      .alert,
    ]
  }

  public func didReceive(response: UNNotificationResponse) {
    let originalNotificationRequest = response.notification.request
    let actionId = response.actionIdentifier

    var actionIdValue: String
    // We turn the two default actions (open/dismiss) into generic strings
    if actionId == UNNotificationDefaultActionIdentifier {
      actionIdValue = "tap"
    } else if actionId == UNNotificationDismissActionIdentifier {
      actionIdValue = "dismiss"
    } else {
      actionIdValue = actionId
    }

    var inputValue: String? = nil
    // If the type of action was for an input type, get the value
    if let inputType = response as? UNTextInputNotificationResponse {
      inputValue = inputType.userText
    }

    // LOCAL PATCH (skjald): `trigger` drops the event when no JS listener is registered, which is
    // always the case for a tap that launches the app cold (the webview does not exist yet).
    // Keep the last tapped meeting-reminder Record where the app's own EventKit plugin can hand it
    // to the webview once it is up (`takePendingReminderAction`), together with the notification's
    // extra data, which the event below does not carry. Same key as that plugin.
    let content = originalNotificationRequest.content
    if content.categoryIdentifier.hasPrefix("meeting-reminder"), actionIdValue == "record" {
      UserDefaults.standard.set(
        [
          "actionId": actionIdValue,
          "extra": content.userInfo["__EXTRA__"] ?? [String: String](),
          "at": Date().timeIntervalSince1970,
        ] as [String: Any],
        forKey: "skjald.reminders.pendingAction")
    }

    try? self.plugin?.trigger(
      "actionPerformed",
      data: ReceivedNotification(
        actionId: actionIdValue,
        inputValue: inputValue,
        notification: toActiveNotification(originalNotificationRequest)
      ))
  }

  // LOCAL PATCH (skjald): `notificationsMap` only holds entries scheduled by *this* process -
  // it force-unwrapped here originally, which crashes `willPresent`/`didReceive` (and so drops
  // the foreground banner, or the action-button tap) for any notification scheduled minutes or
  // hours earlier in a since-terminated app session, e.g. one of this app's own calendar
  // reminders firing after the app was backgrounded and reclaimed under memory pressure.
  // Everything needed for `ActiveNotification` besides `sound`/`attachments` already comes from
  // `request.content` regardless, so a missing map entry only means those two fields fall back
  // to empty rather than the whole handler crashing.
  func toActiveNotification(_ request: UNNotificationRequest) -> ActiveNotification {
    let notificationRequest = notificationsMap[request.identifier]
    return ActiveNotification(
      id: Int(request.identifier) ?? -1,
      title: request.content.title,
      body: request.content.body,
      sound: notificationRequest?.sound ?? "",
      actionTypeId: request.content.categoryIdentifier,
      attachments: notificationRequest?.attachments,
      // LOCAL PATCH (skjald): the extra data the notification was scheduled with. Upstream never
      // sent it, so a tap handler could not tell which meeting a reminder was for.
      extra: request.content.userInfo["__EXTRA__"] as? [String: String]
    )
  }

  func toPendingNotification(_ request: UNNotificationRequest) -> PendingNotification {
    return PendingNotification(
      id: Int(request.identifier) ?? -1,
      title: request.content.title,
      body: request.content.body
    )
  }
}

struct PendingNotification: Encodable {
  let id: Int
  let title: String
  let body: String
}

struct ActiveNotification: Encodable {
  let id: Int
  let title: String
  let body: String
  let sound: String
  let actionTypeId: String
  let attachments: [NotificationAttachment]?
  let extra: [String: String]?
}

struct ReceivedNotification: Encodable {
  let actionId: String
  let inputValue: String?
  let notification: ActiveNotification
}
