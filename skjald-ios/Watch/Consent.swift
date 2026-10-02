import Foundation

/// What the wrist shows between "Record" and the recording itself (design handoff v5.1,
/// "Watch: meeting reminder and consent"). Pure state, so the rules are testable.
enum ConsentStep: Equatable {
  /// No gate: Record starts immediately.
  case none
  /// "Tell the room": the line to say, then "Said it, start".
  case announce
  /// Strict jurisdiction: "Everyone must agree", "Ask on iPhone".
  case strict
  /// Asked on the phone: "n of m agreed", Start enabled when everyone has.
  case waiting(agreed: Int, total: Int)
}

struct ConsentRules: Equatable {
  var announce: Bool
  var strict: Bool

  /// Same rule as the phone's `announcementRequired`: where everyone must agree the screen
  /// comes up whatever the Announce switch says.
  var gated: Bool { announce || strict }

  var firstStep: ConsentStep { strict ? .strict : (announce ? .announce : .none) }
}

extension ConsentStep {
  var canStart: Bool {
    switch self {
    case .none, .announce: return true
    case .strict: return false
    case .waiting(let agreed, let total): return total > 0 && agreed >= total
    }
  }

  /// Progress from the phone, applied only to a card already waiting.
  func updated(agreed: Int, total: Int) -> ConsentStep {
    if case .waiting = self { return .waiting(agreed: max(0, agreed), total: max(0, total)) }
    return self
  }
}
