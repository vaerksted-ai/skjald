import Foundation

/// What the watch does when something takes the microphone (a call, Siri, a timer) while a recording
/// is open. Plain Swift, so `scripts/test-watch-logic.sh` checks it on the Mac.
///
/// watchOS is stricter than iOS about giving audio back to an app in the background: after an
/// interruption ends with the wrist down, `setActive(true)` can fail, and the app cannot be trusted to
/// resume on its own. So it says so (a notification) and waits for the person, instead of ending a
/// recording that is still wanted. What was said before the interruption is already on disk in chunks.
enum ResumePlan: Equatable {
  /// The microphone is ours again: record on.
  case continueRecording
  /// Could not resume in the background: keep the recording open, tell the person, wait.
  case waitForUser
  /// Could not resume with the app in front: nothing more to wait for; keep what exists.
  case stopAndKeep
}

enum InterruptionPolicy {
  /// How long a recording waits for the person to come back before it is saved as it is.
  static let maximumWait: TimeInterval = 10 * 60
  /// An interruption that began and was never heard to end: after this long in the background the
  /// person is told, rather than left recording nothing.
  static let silenceBeforeNotice: TimeInterval = 45

  static func afterEnd(resumed: Bool, appIsActive: Bool) -> ResumePlan {
    if resumed { return .continueRecording }
    return appIsActive ? .stopAndKeep : .waitForUser
  }

  static func shouldNotifyForSilence(secondsSinceBegan: TimeInterval, appIsActive: Bool) -> Bool {
    !appIsActive && secondsSinceBegan >= silenceBeforeNotice
  }

  static func shouldGiveUp(waitedSeconds: TimeInterval) -> Bool {
    waitedSeconds >= maximumWait
  }
}
