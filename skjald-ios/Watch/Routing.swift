import Foundation

/// Where a finished watch recording goes (design handoff, "Apple Watch prototype behaviour"):
/// send immediately if the phone is nearby, or if Process on is Cloud and "Upload from the
/// watch" is on; otherwise queue it and send when a path appears.
enum Route: Equatable {
  /// Hand it to the phone now.
  case viaPhone
  /// Upload straight from the watch (Wi-Fi or cellular): Cloud mode, phone away, toggle on.
  case directToCloud
  /// Keep it on the watch until the phone is in range.
  case queue
}

enum Routing {
  /// The phone uploads to Skjald Cloud; the watch has no upload path and no token of its own yet, so a
  /// direct upload cannot happen: `.directToCloud` is decided but the sender treats it as a queue.
  /// Flip this when the watch can upload by itself.
  static let directUploadImplemented = false

  static func decide(phoneNearby: Bool, processOnCloud: Bool, uploadFromWatch: Bool) -> Route {
    if phoneNearby { return .viaPhone }
    if processOnCloud && uploadFromWatch { return .directToCloud }
    return .queue
  }

  /// What the sender actually does with the decision.
  static func effective(_ route: Route) -> Route {
    route == .directToCloud && !directUploadImplemented ? .queue : route
  }

  /// "Sending to iPhone", or "Uploading" in cloud mode.
  static func sendingTitle(processOnCloud: Bool) -> String { processOnCloud ? "Uploading" : "Sending to iPhone" }

  /// The "sent" screen, following where the meeting is written up (handoff T-27). When the phone
  /// decides per meeting, the watch cannot know yet, so the copy names only the phone.
  struct DeliveredCopy: Equatable {
    var title: String
    var body: String
  }

  /// The note under Record while the recording is being written up, following the same rule.
  static func writingUpText(processOn: ProcessOn) -> String {
    processOn == .cloud ? "Writing up in Skjald Cloud" : "Writing up on iPhone"
  }

  /// The "sent" screen clears itself after this many seconds, so it needs no Done tap.
  static let deliveredClearSeconds: Double = 5

  static func deliveredCopy(processOn: ProcessOn) -> DeliveredCopy {
    switch processOn {
    case .device: return DeliveredCopy(title: "Sent to iPhone", body: "It is being written up on your phone.")
    case .cloud: return DeliveredCopy(title: "Sent", body: "Being written up in Skjald Cloud.")
    case .ask: return DeliveredCopy(title: "Sent to iPhone", body: "Your phone writes it up.")
    }
  }
}

/// Where the phone writes meetings up, from the context value `processOn` (`Wire.ctxProcessOn`):
/// on the phone, in Skjald Cloud, or decided per meeting on the phone ("ask"). Anything the watch
/// does not know reads as the phone, so the wrist never claims Cloud when the audio stays there.
enum ProcessOn: String, Equatable {
  case device, cloud, ask

  init(context value: String?) {
    self = value.flatMap(ProcessOn.init(rawValue:)) ?? .device
  }
}
