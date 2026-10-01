import Foundation

/// What the watch app tells its complication. The complication is a separate process, so the
/// two meet in an App Group's defaults. Without the App Group entitlement (an unsigned or
/// Personal Team build) `UserDefaults(suiteName:)` still works but is not shared: the
/// complication then shows "Tap to record" and no next meeting, which is a fine fallback.
enum SharedState {
  static let suite = "group.skjald.vaerksted.ai.watch"
  static let nextTitleKey = "next.title"
  static let nextStartKey = "next.startMs"
  static let recordingKey = "recording"

  static var defaults: UserDefaults { UserDefaults(suiteName: suite) ?? .standard }

  struct NextMeeting: Equatable {
    var title: String
    var start: Date
  }

  static func nextMeeting(now: Date = Date()) -> NextMeeting? {
    guard let title = defaults.string(forKey: nextTitleKey), !title.isEmpty else { return nil }
    let ms = defaults.double(forKey: nextStartKey)
    guard ms > 0 else { return nil }
    let start = Date(timeIntervalSince1970: ms / 1000)
    // A meeting that ended more than 15 minutes ago is not "next" any more.
    return start.addingTimeInterval(15 * 60) > now ? NextMeeting(title: title, start: start) : nil
  }

  static func setNextMeeting(title: String?, startMs: Double?) {
    defaults.set(title, forKey: nextTitleKey)
    defaults.set(startMs, forKey: nextStartKey)
  }

  /// URL the complication and the notification open: straight into recording.
  static let recordURL = URL(string: "skjaldwatch://record")!
  static let hhmm: DateFormatter = {
    let f = DateFormatter()
    f.dateFormat = "HH:mm"
    return f
  }()
}
