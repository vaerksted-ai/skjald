// LOCAL MODIFICATION (not produced by `tauri ios init`): the recording Live Activity.
// Compiled into BOTH the app target and the SkjaldLiveActivity widget extension (see
// project.yml) - ActivityKit matches an activity to its widget by this type, so each
// side needs its own copy of the same definition.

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
    /// Ticks once a second while recording; the widget scrolls the waveform by it, since a
    /// Live Activity cannot run its own animation.
    var phase: Int = 0
    /// Stop was pressed and the take is being saved. The activity stays up saying so until the
    /// core ends it: dismissing it at once left a recording with no sign on screen when the
    /// stop was slow or failed.
    var stopping: Bool = false
  }

  /// The session title, for the expanded Dynamic Island.
  var title: String
}

/// Stop on the lock screen / Dynamic Island. A `LiveActivityIntent` runs in the
/// app's process (which keeps running while recording, via the audio background
/// mode), where the recording-session plugin relays this notification to Rust,
/// and Rust to the webview, which stops the recording like the in-app Stop does.
@available(iOS 17.0, *)
struct StopRecordingIntent: LiveActivityIntent {
  static var title: LocalizedStringResource = "Stop recording"
  static var openAppWhenRun: Bool = false

  func perform() async throws -> some IntentResult {
    // Ask for the stop first, then show "Stopping" on the activity right away: the real stop
    // (flushing and encoding the take) takes a moment, and until something changed the button
    // looked like it had done nothing. The core ends the activity once the take is stopped.
    NotificationCenter.default.post(name: Notification.Name("skjald.liveActivity.stopRequested"), object: nil)
    for activity in Activity<SkjaldRecordingAttributes>.activities {
      var state = activity.content.state
      state.stopping = true
      await activity.update(ActivityContent(state: state, staleDate: nil))
    }
    return .result()
  }
}

// MARK: System actions (v5.1 "System integration")
//
// Start / Stop / Send the last outcome from Shortcuts, the
// Lock Screen and Control Center button, and the Action button. All of them run in the app's
// process and do the same thing: say what was asked. `tauri-plugin-recording-session` turns it
// into a `recording-session-event` (`start_requested`, `stop_requested`,
// `send_last_requested`) that the webview acts on, because the recording state lives there.

enum SkjaldSystemAction {
  static let notification = Notification.Name("skjald.systemAction")
  static let pendingKey = "skjald.pendingSystemActions"

  /// Kept in defaults as well as posted: an intent that launches the app cold runs before the
  /// plugin exists, and the plugin reads what is waiting when it starts.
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

/// The Lock Screen / Control Center Record button and the iPhone Action button. The app opens,
/// and the record flow asks to announce first if that is on.
@available(iOS 16.0, *)
struct StartRecordingControlIntent: AppIntent {
  static var title: LocalizedStringResource = "Start recording"
  static var description = IntentDescription("Starts recording a meeting.")
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request("start_requested")
    return .result()
  }
}
