import Foundation

/// The rules of the recording screen's controls (handoff T-26 and T-27): the press-and-hold on Stop, a
/// deliberate Pause, the length limit, the ended-early notice and the note under Record. Plain Swift, so
/// `scripts/test-watch-logic.sh` checks them on the Mac. `Recorder` and `RecordingView` apply them.

/// Stop needs a press and hold, so a brush of the wrist does not end a meeting. While the finger is
/// down the pill fills with the sunset gradient; a tap that lets go early shows "Hold to stop" instead.
/// VoiceOver, Switch Control and AssistiveTouch get a plain activate that stops at once.
enum HoldToStop {
  /// How long the press must last.
  static let seconds: TimeInterval = 0.6
  /// How long "Hold to stop" stays on screen after a tap.
  static let hintSeconds: TimeInterval = 1.5

  /// How much of the pill is filled after holding this long, 0 to 1.
  static func fill(heldFor seconds: TimeInterval) -> Double {
    min(1, max(0, seconds / Self.seconds))
  }

  /// The hold was long enough: stop.
  static func stops(heldFor seconds: TimeInterval) -> Bool { seconds >= Self.seconds }

  enum Release: Equatable { case stop, hint }

  /// What letting go means: a finished hold stops, anything shorter is a tap that earns the hint.
  static func release(heldFor seconds: TimeInterval) -> Release { stops(heldFor: seconds) ? .stop : .hint }
}

/// A pause the person asked for, as opposed to `waitingToResume`, which is the watch waiting for the
/// microphone after a call took it. The two never mix: a deliberate pause is left alone when the app
/// comes to the front or the system says an interruption ended, and only Resume (or Stop) ends it.
///
/// A pause closes the chunk in hand and sends it to the phone, like an interruption does, so what was
/// said is on disk and nothing is lost if the app is killed while paused. Resume opens the next chunk
/// index, so chunk indices stay in order and durations and marker offsets (recorded seconds, which
/// the phone joins by) are unaffected by how long the pause lasted.
enum PauseRules {
  /// Pause is offered while recording and not already paused. Not while waiting after an
  /// interruption: the microphone is already gone, and Resume there is `resumeIfWaiting`.
  static func canPause(isRecording: Bool, paused: Bool, waitingToResume: Bool) -> Bool {
    isRecording && !paused && !waitingToResume
  }

  static func canResume(isRecording: Bool, paused: Bool) -> Bool { isRecording && paused }

  /// Coming to the front resumes an interruption wait, never a deliberate pause.
  static func resumesOnActivate(paused: Bool, waitingToResume: Bool) -> Bool { !paused && waitingToResume }

  /// The system saying an interruption ended takes the microphone back, unless the person paused.
  static func resumesOnInterruptionEnd(paused: Bool) -> Bool { !paused }

  /// A mark needs audio to mark.
  static func canMark(isRecording: Bool, paused: Bool) -> Bool { isRecording && !paused }
}

/// The longest recording. It counts recorded time, not wall time: a pause or an interruption does not
/// count, because the phone joins the chunks and a meeting with a long break is still one meeting.
enum RecordingLimit {
  static let recordedSeconds: TimeInterval = 3 * 60 * 60

  static func reached(recordedSeconds: TimeInterval) -> Bool { recordedSeconds >= Self.recordedSeconds }
}

/// What the wrist says when a recording ended without the person stopping it: the app was killed and the
/// recording was queued at the next launch, or the wait after a call ran out. One plain line with the
/// length that was saved, never anything from the audio. It shows as the note under Record until the
/// person taps it away or starts another recording; the give-up also posts it as a notification.
enum EarlyEndNotice {
  /// Watch-local: the line waiting to be shown (UserDefaults key). Empty when there is none.
  static let key = "notice.endedEarly"
  static func title(in language: WatchLanguage = .current) -> String { WatchCopy.t("Recording ended early", in: language) }

  /// "42 min saved". Under a minute says so, rather than showing 0. The give-up notification's body.
  static func saved(seconds: TimeInterval, in language: WatchLanguage = .current) -> String {
    let minutes = Int(seconds / 60)
    return minutes < 1 ? WatchCopy.t("Under 1 min saved", in: language) : WatchCopy.minutesSaved(minutes, in: language)
  }

  /// "41:08", the recorded length at which it ended.
  static func clock(seconds: TimeInterval) -> String {
    let total = Int(max(0, seconds))
    return String(format: "%02d:%02d", total / 60, total % 60)
  }

  /// The note on the wrist: "Ended early at 41:08. Saved."
  static func line(seconds: TimeInterval, in language: WatchLanguage = .current) -> String {
    WatchCopy.endedEarly(at: clock(seconds: seconds), in: language)
  }

  static func remember(seconds: TimeInterval) { UserDefaults.standard.set(line(seconds: seconds), forKey: key) }
  static func clear() { UserDefaults.standard.removeObject(forKey: key) }
}

/// The one note under Record on the start screen (mockup "Core": status row). Only one shows at a time,
/// in this order: a failure to start, an early end, a recording on its way to the phone (with its
/// progress), "Sent", a recording still waiting for the phone, a write-up that is ready, a write-up in
/// progress. Record stays on the screen under every one of them. Plain rules, so `scripts/test-watch-logic.sh` checks them.
enum StartNote: Equatable {
  case failure(String)
  case endedEarly(String)
  /// On its way to the phone, 0 to 1. Record stays available: a long transfer must not hide it.
  case sending(Double)
  /// The phone has it. Clears itself after `Routing.deliveredClearSeconds`.
  case sent
  /// Saved on the watch, the phone has not taken it yet.
  case queued
  /// The write-up is finished on the phone: tap to open it there.
  case ready
  /// The phone took the recording and is writing it up.
  case writingUp

  /// How long "writing up" stays after the phone took a recording, if the phone never says it is done
  /// (the watch does not hear about a failed write-up). Minutes.
  static let writingUpMinutes: Double = 30

  static func pick(
    failure: String?, endedEarly: String, sending: Double? = nil, sent: Bool = false, queued: Bool, ready: Bool,
    writingUpSince: Date?, now: Date = Date()
  ) -> StartNote? {
    if let failure, !failure.isEmpty { return .failure(failure) }
    if !endedEarly.isEmpty { return .endedEarly(endedEarly) }
    if let sending { return .sending(sending) }
    if sent { return .sent }
    if queued { return .queued }
    if ready { return .ready }
    if let since = writingUpSince, now.timeIntervalSince(since) < writingUpMinutes * 60 { return .writingUp }
    return nil
  }
}
