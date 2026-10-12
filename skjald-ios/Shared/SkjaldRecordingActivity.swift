// The recording Live Activity's attributes, its Stop intent and the system-action hand-off.
// Compiled into BOTH the app target and the SkjaldLiveActivity widget extension (project.yml):
// ActivityKit matches an activity to its widget by the attributes type, so each side needs its
// own copy of the same definition. Ported from frontend/src-tauri/gen/apple/Shared, minus Mark
// (v5 has no Mark in the Live Activity).

import ActivityKit
import AppIntents
import Foundation

@available(iOS 16.1, *)
struct SkjaldRecordingAttributes: ActivityAttributes {
  public struct ContentState: Codable, Hashable {
    /// Paused: the widget shows the frozen `elapsedSeconds` instead of a running timer.
    var paused: Bool
    /// Recording start less paused time, so a system timer from here shows active time.
    var timerStart: Date
    var elapsedSeconds: Double
  }

  /// The session title, for the expanded Dynamic Island.
  var title: String
}

/// What the outside world asked for (Live Activity Stop, Shortcuts, the Control Center button).
/// Every request runs in the app's process and only says what was asked: the recording state lives
/// in the app, which acts on it (`Features/System/SystemActions.swift`).
enum SkjaldSystemAction {
  static let notification = Notification.Name("skjald.systemAction")
  static let pendingKey = "skjald.pendingSystemActions"

  static let start = "start_requested"
  static let stop = "stop_requested"
  static let sendLast = "send_last_requested"
  static let ask = "ask_requested"

  /// Kept in defaults as well as posted: an intent that launches the app cold runs before the app
  /// has an observer, and the app reads what is waiting when it starts.
  static func request(_ kind: String) {
    var pending = UserDefaults.standard.stringArray(forKey: pendingKey) ?? []
    pending.append(kind)
    UserDefaults.standard.set(pending, forKey: pendingKey)
    NotificationCenter.default.post(name: notification, object: nil)
  }

  /// Everything waiting, oldest first; empties the list.
  static func drain() -> [String] {
    let pending = UserDefaults.standard.stringArray(forKey: pendingKey) ?? []
    UserDefaults.standard.removeObject(forKey: pendingKey)
    return pending
  }
}

/// Stop on the lock screen / Dynamic Island. A `LiveActivityIntent` runs in the app's process
/// (which keeps running while recording, via the audio background mode).
@available(iOS 17.0, *)
struct StopRecordingIntent: LiveActivityIntent {
  static var title: LocalizedStringResource = "Stop recording"
  static var openAppWhenRun: Bool = false

  func perform() async throws -> some IntentResult {
    // Ask for the stop first, then dismiss the activity right away: the real stop (flushing and
    // saving the take) takes a moment, and until the activity went away the button looked like it
    // had done nothing. The app ends it again afterwards, which is harmless.
    SkjaldSystemAction.request(SkjaldSystemAction.stop)
    for activity in Activity<SkjaldRecordingAttributes>.activities {
      await activity.end(nil, dismissalPolicy: .immediate)
    }
    return .result()
  }
}

/// The Lock Screen / Control Center Record button and the iPhone Action button. The app opens and
/// the record flow starts (it asks to announce first if that is on).
@available(iOS 16.0, *)
struct StartRecordingControlIntent: AppIntent {
  static var title: LocalizedStringResource = "Start recording"
  static var description = IntentDescription("Starts recording a meeting.")
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request(SkjaldSystemAction.start)
    return .result()
  }
}
