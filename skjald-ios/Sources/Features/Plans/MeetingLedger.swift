import Foundation

/// The gate in front of every way of starting a meeting, as a pure rule: no Keychain, no StoreKit, no UIKit, so
/// `scripts/test-plans.sh` runs it on the Mac.
///
/// On-device use is free with no meeting limit (Sebastian, 10 Dec 2026): recording, an imported file and the Apple Watch
/// always pass, on every plan and with no account, and nothing is counted. The 3 free meetings and the monthly meeting
/// caps are gone. A limit now only exists where Skjald Cloud is used, and the service holds it (words a month, see
/// `PlanLogic.allowance` and `CloudWaitReason.quota`), so the phone has nothing to count.
///
/// `MeetingGate.blocked` and its dialog are no longer reachable. They are left in place so this change stays small; the
/// Cloud plans task removes them with the old plan cards.

/// What the gate says about the next meeting.
enum MeetingGate: Equatable {
    enum Reason: Equatable { case freeUsed, periodUsed }

    /// Allowed. `left` is nil when the plan has no meeting limit; `resets` is the day the count starts over (a paid plan's
    /// renewal), nil for the free meetings, which never do.
    case open(left: Int?, resets: Date?)
    /// Refused: the next take needs a plan. `resets` is when this month's meetings come back (a paid plan), nil for the
    /// free meetings. `tier` is the paid plan whose month is used up, nil for the free meetings: it decides which plan the
    /// paywall offers next.
    case blocked(Reason, resets: Date?, tier: SkjaldTier? = nil)

    var isOpen: Bool { if case .open = self { return true } else { return false } }

    /// What is left once the meeting that is about to start is saved (the record screen counts that one as spoken for).
    var afterThisMeeting: MeetingGate {
        guard case .open(let left?, let resets) = self else { return self }
        return .open(left: max(0, left - 1), resets: resets)
    }
}

enum MeetingRules {
    /// Whether the next take may start. Always: on-device use has no meeting limit.
    static func gate() -> MeetingGate { .open(left: nil, resets: nil) }
}
