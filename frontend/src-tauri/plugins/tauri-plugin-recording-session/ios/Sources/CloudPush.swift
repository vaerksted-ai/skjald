import Foundation
import ObjectiveC
import UIKit

/// APNs for Skjald Cloud: registers for remote notifications, keeps the device token, and turns a
/// silent push (`content-available`) into an event for the Rust core.
///
/// tao's `AppDelegate` has none of the three remote-notification methods, so they are added at
/// runtime (`install`, called from the plugin's Rust `init` before `UIApplicationMain`), the same
/// way `SkjaldCloudUploader.install` adds `handleEventsForBackgroundURLSession`. If tao ever
/// implements one of them itself, that one is left alone (logged) and push degrades, never crashes.
///
/// Without the Push Notifications capability (free Personal Team) `SkjaldCapabilities.push` is
/// false: nothing is registered and nothing is logged beyond one line. UNVERIFIED on a device.
final class SkjaldCloudPush {
  static let shared = SkjaldCloudPush()
  static let tokenKey = "skjald.cloud.pushToken"
  static let environmentKey = "skjald.cloud.pushEnvironment"
  /// Job ids from pushes that arrived before the plugin was listening (a cold launch by a silent
  /// push). The plugin drains them into `cloud_push_received` events.
  static let pendingPushKey = "skjald.cloud.pendingPushJobs"
  /// Posted on the main queue for each push; `userInfo["jobId"]`.
  static let pushReceived = Notification.Name("skjald.cloud.pushReceived")

  private static var installed = false

  static func install() {
    guard !installed else { return }
    installed = true
    guard SkjaldCapabilities.push else {
      NSLog("[skjald-cloud-push] no Push Notifications capability in this build; push is off")
      return
    }
    NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
      shared.registerNow()
    }
    guard let cls = NSClassFromString("AppDelegate") else {
      NSLog("[skjald-cloud-push] no AppDelegate class yet; push callbacks not hooked")
      return
    }
    func add(_ name: String, _ imp: IMP, _ types: String) {
      let sel = NSSelectorFromString(name)
      if class_getInstanceMethod(cls, sel) != nil {
        NSLog("[skjald-cloud-push] AppDelegate already has \(name); leaving it")
        return
      }
      NSLog("[skjald-cloud-push] added \(name): \(class_addMethod(cls, sel, imp, types))")
    }
    // The three callbacks are C function pointers, so they may capture nothing. A bare `shared` in
    // a static method is `Self.shared`, which captures the metatype; name the type instead.
    let didRegister: @convention(c) (AnyObject, Selector, AnyObject, NSData) -> Void = { _, _, _, token in
      SkjaldCloudPush.shared.store(token: SkjaldCloudLogic.hex(token as Data))
    }
    let didFail: @convention(c) (AnyObject, Selector, AnyObject, NSError) -> Void = { _, _, _, error in
      NSLog("[skjald-cloud-push] registration failed: \(error.localizedDescription)")
    }
    let didReceive: @convention(c) (AnyObject, Selector, AnyObject, NSDictionary, AnyObject) -> Void = { _, _, _, userInfo, handler in
      SkjaldCloudPush.shared.handle(userInfo: userInfo as? [AnyHashable: Any] ?? [:], handler: handler)
    }
    add("application:didRegisterForRemoteNotificationsWithDeviceToken:", unsafeBitCast(didRegister, to: IMP.self), "v@:@@")
    add("application:didFailToRegisterForRemoteNotificationsWithError:", unsafeBitCast(didFail, to: IMP.self), "v@:@@")
    add("application:didReceiveRemoteNotification:fetchCompletionHandler:", unsafeBitCast(didReceive, to: IMP.self), "v@:@@@?")
  }

  /// Main thread. Safe to call repeatedly: Apple recommends registering at every launch.
  func registerNow() {
    guard SkjaldCapabilities.push else { return }
    UIApplication.shared.registerForRemoteNotifications()
  }

  private func store(token: String) {
    let defaults = UserDefaults.standard
    defaults.set(token, forKey: SkjaldCloudPush.tokenKey)
    defaults.set(SkjaldCapabilities.environment, forKey: SkjaldCloudPush.environmentKey)
  }

  /// The token the system last gave, with its environment; nil until iOS has answered once.
  var current: (token: String, environment: String)? {
    guard SkjaldCapabilities.push, let t = UserDefaults.standard.string(forKey: SkjaldCloudPush.tokenKey), !t.isEmpty else { return nil }
    return (t, SkjaldCapabilities.environment)
  }

  /// A push arrived (foreground, or woken in the background by `content-available`). The visible
  /// banner is the service's own alert, so no local notification is posted here; the job is only
  /// marked notified so the background poll does not announce it a second time, and the core is told
  /// to fetch the result. The system gives about 30 seconds: finish after 25 or when told.
  private func handle(userInfo: [AnyHashable: Any], handler: AnyObject) {
    let block = unsafeBitCast(handler, to: (@convention(block) (UInt) -> Void).self)
    let jobId = userInfo["jobId"] as? String
    if let jobId, !jobId.isEmpty {
      SkjaldCloudPoll.markNotified(jobId)
      let defaults = UserDefaults.standard
      var pending = defaults.stringArray(forKey: SkjaldCloudPush.pendingPushKey) ?? []
      pending.append(jobId)
      defaults.set(Array(pending.suffix(50)), forKey: SkjaldCloudPush.pendingPushKey)
    }
    DispatchQueue.main.async {
      NotificationCenter.default.post(name: SkjaldCloudPush.pushReceived, object: nil, userInfo: jobId.map { ["jobId": $0] })
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 25) { block(0) }  // UIBackgroundFetchResult.newData
  }

  /// Takes the job ids of pushes not yet turned into events.
  static func drainPending() -> [String] {
    let defaults = UserDefaults.standard
    let ids = defaults.stringArray(forKey: pendingPushKey) ?? []
    defaults.removeObject(forKey: pendingPushKey)
    return ids
  }
}

@_cdecl("skjald_cloud_push_install")
public func skjaldCloudPushInstall() {
  SkjaldCloudPush.install()
  SkjaldCloudPoll.register()
}
