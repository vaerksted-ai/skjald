import Foundation

/// The one question every way of starting a meeting asks first: may the next take start? A take from the Record pill, an
/// imported file and the Apple Watch all go through `check()`.
///
/// On-device use is free with no meeting limit, so the answer is always yes and nothing is counted (the rules are in
/// `MeetingRules`, tested by `scripts/test-plans.sh`). The question stays as the one place a limit would be asked, and it
/// never touches a recording that already exists.
@MainActor
final class MeetingAllowance: ObservableObject {
    static let shared = MeetingAllowance()

    /// What the last check found: shown as "meetings left" on the record screen (nothing, while there is no limit).
    @Published private(set) var gate: MeetingGate = .open(left: nil, resets: nil)
    /// Why the plan sheet was opened by the gate; nil when it was opened by choice (Settings, "See plans"). The gate no longer
    /// closes, so nothing sets it now.
    @Published private(set) var blockedReason: MeetingGate.Reason?
    /// The paid plan whose month was used up when the gate opened the plan sheet; nil otherwise.
    @Published private(set) var blockedTier: SkjaldTier?

    /// Whether the next take may start.
    @discardableResult
    func check() async -> MeetingGate {
        let found = MeetingRules.gate()
        gate = found
        return found
    }

    /// "View plans" on the gate's dialog: the plan sheet opens for this reason.
    func openPlans(for reason: MeetingGate.Reason) {
        blockedReason = reason
        if case .blocked(_, _, let tier) = gate { blockedTier = tier }
    }

    /// The plan sheet has closed: it was only for that reason while it was open.
    func clearBlockedReason() { blockedReason = nil; blockedTier = nil }
}
