import SwiftUI

/// v5 Night edition, from the watch section of the prototype. The watch is always on #000.
enum Palette {
  static let pink = Color(red: 1.0, green: 0.31, blue: 0.64)  // #FF4FA3
  static let cyan = Color(red: 0.36, green: 0.90, blue: 1.0)  // #5CE6FF
  static let amber = Color(red: 1.0, green: 0.54, blue: 0.36)  // #FF8A5B
  static let violet = Color(red: 0.48, green: 0.29, blue: 1.0)  // #7A4BFF
  static let sunset = LinearGradient(colors: [amber, pink, violet], startPoint: .topLeading, endPoint: .bottomTrailing)
}
