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
}
