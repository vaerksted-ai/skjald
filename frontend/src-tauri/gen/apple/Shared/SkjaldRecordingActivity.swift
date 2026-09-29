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
    NotificationCenter.default.post(name: Notification.Name("skjald.liveActivity.stopRequested"), object: nil)
    return .result()
  }
}
