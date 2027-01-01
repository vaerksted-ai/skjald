import SwiftUI

/// v5 Night edition, from the watch section of the prototype. The watch is always on #000.
enum Palette {
  static let pink = Color(red: 1.0, green: 0.31, blue: 0.64)  // #FF4FA3
  static let cyan = Color(red: 0.36, green: 0.90, blue: 1.0)  // #5CE6FF
  static let amber = Color(red: 1.0, green: 0.54, blue: 0.36)  // #FF8A5B
  static let violet = Color(red: 0.48, green: 0.29, blue: 1.0)  // #7A4BFF
  static let dim = Color(red: 0.604, green: 0.592, blue: 0.722)  // #9A97B8
  static let body = Color(red: 0.788, green: 0.776, blue: 0.863)  // #C9C6DC
  static let waiting = Color(red: 1.0, green: 0.816, blue: 0.541)  // #FFD08A
  static let track = Color(red: 0.145, green: 0.137, blue: 0.235)  // #25233C
  static let key = Color(red: 0.090, green: 0.086, blue: 0.165)  // #17162A (secondary button)
  static let ink = Color(red: 0.055, green: 0.051, blue: 0.11)  // #0E0D1C
  /// Glass fill and its hairline, for the secondary controls (Pause, the Stop pill at rest).
  static let glass = Color(red: 0.953, green: 0.933, blue: 0.965).opacity(0.10)  // #F3EEF6 at 10%
  static let hairline = Color(red: 0.953, green: 0.933, blue: 0.965).opacity(0.20)  // #F3EEF6 at 20%
  static let sunset = LinearGradient(colors: [amber, pink, violet], startPoint: .topLeading, endPoint: .bottomTrailing)
  /// The deeper stops (#B8336E, #7A2E8F, #3D2A8F): white labels on it read 5.6:1 or more.
  static let sunsetDeep = LinearGradient(colors: [Color(red: 0.722, green: 0.2, blue: 0.431), Color(red: 0.478, green: 0.18, blue: 0.561), Color(red: 0.239, green: 0.165, blue: 0.561)], startPoint: .topLeading, endPoint: .bottomTrailing)
  /// The 1 pt rim on the deep sunset Record pill: white at 30 %, so its violet end holds 3:1 against the black screen.
  static let sunsetRim = Color.white.opacity(0.30)
  static let sunsetAcross = LinearGradient(colors: [amber, pink, violet], startPoint: .leading, endPoint: .trailing)
  /// The deep stops laid left to right: the hold-to-stop fill runs under the white Stop label, so it needs 4.5:1.
  static let sunsetDeepAcross = LinearGradient(colors: [Color(red: 0.722, green: 0.2, blue: 0.431), Color(red: 0.478, green: 0.18, blue: 0.561), Color(red: 0.239, green: 0.165, blue: 0.561)], startPoint: .leading, endPoint: .trailing)
}
