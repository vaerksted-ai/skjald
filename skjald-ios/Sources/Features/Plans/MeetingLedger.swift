import Foundation

/// The meeting counter behind the free meetings and the entry plan, as pure rules: no Keychain, no StoreKit, no UIKit,
/// so `scripts/test-plans.sh` runs them on the Mac. `MeetingAllowance` keeps the ledger in the Keychain.
///
/// Who is counted: **Free** has `PlanConfig.freeMeetings` meetings in all, once per device (the ledger is in the phone's own
/// Keychain, with iCloud sync off, so a reinstall does not hand them out again but a second phone has its own). **Minimum** has
/// `PlanConfig.entryMeetingsPerMonth` in each monthly period, counted from the date the product was first bought (the
/// same rule as the service's `periodFor`). **Standard** (`PlanConfig.personalMeetingsPerMonth`) and **Business**
/// (`PlanConfig.businessMeetingsPerMonth`) count the same way with their own caps (CCO, 20 Nov 2026); the service's
/// word ceiling still applies to their Cloud use. A meeting counts when it is saved, never when it starts, and a discarded take does not
/// count. The gate only decides whether the next take may start: a recording that already exists is never refused.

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

/// Meetings used. `freeUsed` is for good; `paidUsed` belongs to the period that starts at `periodStart`.
struct MeetingLedger: Codable, Equatable {
    var freeUsed = 0
    /// Seconds since 1970 of the start of the period `paidUsed` counts in; nil before the first paid meeting.
    var periodStart: Double?
    var paidUsed = 0

    /// Two copies of the ledger (the Keychain's and the app's own backup of it, which stands in when a build has no usable
    /// Keychain) become the one that has used the most, so neither can hand meetings back.
    func merged(with other: MeetingLedger) -> MeetingLedger {
        var merged = MeetingLedger(freeUsed: max(freeUsed, other.freeUsed), periodStart: periodStart, paidUsed: paidUsed)
        switch (periodStart, other.periodStart) {
        case (nil, _):
            merged.periodStart = other.periodStart
            merged.paidUsed = other.paidUsed
        case (_?, nil):
            break
        case (let mine?, let theirs?):
            if theirs > mine {
                merged.periodStart = theirs
                merged.paidUsed = other.paidUsed
            } else if theirs == mine {
                merged.paidUsed = max(paidUsed, other.paidUsed)
            }
        }
        return merged
    }
}

enum MeetingRules {
    /// Whether the next take may start under `plan`.
    static func gate(plan: PlanState, ledger: MeetingLedger, now: Date = Date()) -> MeetingGate {
        switch plan.kind {
        case .free:
            let left = max(0, PlanConfig.freeMeetings - ledger.freeUsed)
            return left > 0 ? .open(left: left, resets: nil) : .blocked(.freeUsed, resets: nil)
        case .entry, .personal, .business:
            guard let tier = plan.tier else { return .open(left: nil, resets: nil) }
            let period = self.period(of: plan, now: now)
            let used = ledger.periodStart == period.start.timeIntervalSince1970 ? ledger.paidUsed : 0
            let left = max(0, PlanConfig.meetingsPerMonth(for: tier) - used)
            return left > 0 ? .open(left: left, resets: period.end) : .blocked(.periodUsed, resets: period.end, tier: tier)
        }
    }

    /// The ledger after a meeting was saved under `plan`.
    static func recordSaved(_ ledger: MeetingLedger, plan: PlanState, now: Date = Date()) -> MeetingLedger {
        var next = ledger
        switch plan.kind {
        case .free:
            next.freeUsed += 1
        case .entry, .personal, .business:
            let start = period(of: plan, now: now).start.timeIntervalSince1970
            next.paidUsed = (ledger.periodStart == start ? ledger.paidUsed : 0) + 1
            next.periodStart = start
        }
        return next
    }

    // MARK: Periods

    /// The monthly period of a paid plan that holds `now`. Without a purchase date (StoreKit gave none) the period
    /// starts now, so the person is never refused for a date the app lacks.
    static func period(of plan: PlanState, now: Date) -> (start: Date, end: Date) {
        guard let anchor = PlanLogic.instant(plan.purchasedAt) else { return (now, addMonths(now, 1)) }
        return period(anchor: anchor, now: now)
    }

    /// The monthly window that contains `now`, aligned to `anchor` (`periodFor` in cloud/src/quota.ts).
    static func period(anchor: Date, now: Date) -> (start: Date, end: Date) {
        let calendar = utc
        let parts = calendar.dateComponents([.year, .month], from: anchor, to: now)
        var n = max(0, (parts.year ?? 0) * 12 + (parts.month ?? 0))
        while n > 0 && addMonths(anchor, n) > now { n -= 1 }
        while n < 120_000, addMonths(anchor, n + 1) <= now { n += 1 }
        return (addMonths(anchor, n), addMonths(anchor, n + 1))
    }

    /// anchor + n calendar months in UTC, the day kept when the month has it and clamped when it does not
    /// (31 Jan + 1 month = 28 Feb), always counted from the anchor (31 Jan + 2 months = 31 Mar).
    static func addMonths(_ anchor: Date, _ n: Int) -> Date {
        utc.date(byAdding: .month, value: n, to: anchor) ?? anchor
    }

    private static var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC") ?? .current
        return calendar
    }
}
