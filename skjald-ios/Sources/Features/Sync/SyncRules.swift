import Foundation

// The words and rules of sync (T-28), as plain data and pure functions. Foundation only, so
// scripts/test-sync-rules.sh checks them on the Mac without the app or the Rust core. The views and `SyncModel` only
// draw and call. Copy is short, concrete and honest; nothing here ends in an exclamation mark.

// MARK: State

/// Where sync stands, as the core reports it (`SyncStatusView`), with the time already parsed.
struct SyncSnapshot: Equatable {
    var enabled = false
    /// "signed_out" | "frozen" | "revoked" | "erased" | "needs_key", or nil.
    var paused: String?
    var lastSyncedAt: Date?
    var pending = 0
    var failed = 0
    var devices = 0
    var hoursUsed = 0.0
    var hoursCap: Int?
    var hoursOver = 0.0
    var heldBack = 0
    var needsKeyRecords = 0
    var newerVersionRecords = 0
    /// "new" | "30d" | "all".
    var history: String?
    var errorCode: String?
    var error: String?
}

/// A device on the account, as far as this phone knows (the list is fetched, the names are remembered for Home).
struct SyncDeviceInfo: Equatable, Codable {
    var id: String
    var name: String
    var platform: String
}

// MARK: Notices

/// One quiet line about sync that needs saying: under the Sync block, and (shortened) in Home's header.
struct SyncNotice: Equatable {
    enum Action: Equatable { case none, plans, signIn, recoveryCode, devices, turnOff, turnOn, update }
    var text: String
    /// What Home's header says: one short line.
    var short: String
    var action: Action = .none
    /// Worth showing in Home only when it has lasted (a dropped connection is not news).
    var transient = false
    /// True for the notices that tell the person something is stuck (pink); the rest are dim.
    var needsAttention = false
}

enum SyncCopy {
    // MARK: Lines

    /// "On 2 devices · last synced 5 min ago".
    static func devicesLine(devices: Int, lastSynced: Date?, now: Date) -> String {
        let last = lastSynced.map { "last synced \(ago($0, now: now))" } ?? "not synced yet"
        guard devices > 0 else { return last.prefix(1).uppercased() + last.dropFirst() }
        return "On \(devices) \(devices == 1 ? "device" : "devices") · \(last)"
    }

    static func ago(_ date: Date, now: Date, calendar: Calendar = .current) -> String {
        let s = now.timeIntervalSince(date)
        if s < 45 { return "just now" }
        if s < 3600 { let m = max(1, Int((s / 60).rounded())); return "\(m) min ago" }
        if s < 86_400 { return "\(Int(s / 3600)) h ago" }
        if s < 172_800 { return "yesterday" }
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = calendar
        f.timeZone = calendar.timeZone
        f.dateFormat = calendar.component(.year, from: date) == calendar.component(.year, from: now) ? "d MMM" : "d MMM yyyy"
        return f.string(from: date)
    }

    /// "86" / "3.5" / "0": whole hours once past ten.
    static func hours(_ value: Double) -> String {
        let v = max(0, value)
        if v >= 10 { return String(Int(v.rounded())) }
        let tenth = (v * 10).rounded() / 10
        return tenth == tenth.rounded() ? String(Int(tenth)) : String(format: "%.1f", tenth)
    }

    /// "86 of 200 hours", or "12 hours" while the plan's hours are unknown.
    static func hoursLine(used: Double, cap: Int?) -> String {
        guard let cap, cap > 0 else { return "\(hours(used)) \(hours(used) == "1" ? "hour" : "hours")" }
        return "\(hours(used)) of \(cap) hours"
    }

    static func hoursSpoken(used: Double, cap: Int?) -> String {
        guard let cap, cap > 0 else { return "\(hours(used)) hours of synced meetings" }
        return "\(hours(used)) of \(cap) hours of synced meetings used"
    }

    static func hoursFraction(used: Double, cap: Int?) -> Double {
        guard let cap, cap > 0 else { return 0 }
        return min(1, max(0, used / Double(cap)))
    }

    /// "12 hours over your 200. 3 meetings wait here and nothing was removed."
    static func overLine(over: Double, cap: Int?, held: Int) -> String? {
        guard held > 0, over > 0 else { return nil }
        let against = cap.map { " over your \($0)" } ?? " over your plan"
        return "\(hours(over)) \(hours(over) == "1" ? "hour" : "hours")\(against). \(held) \(held == 1 ? "meeting waits" : "meetings wait") here and nothing was removed."
    }

    // MARK: Notices

    /// The one thing worth saying about sync right now, or nil. `signedIn` is the Cloud account, which the core's
    /// pause only learns about at the next run.
    static func notice(_ s: SyncSnapshot, signedIn: Bool) -> SyncNotice? {
        // The synced copy was deleted elsewhere: sync switched itself off here, so this comes before "off".
        if s.paused == "erased" {
            return SyncNotice(
                text: "The synced copy was deleted, so sync is off on this phone. Everything here is kept. Turn sync on again to upload it afresh.",
                short: "Sync is off: the synced copy was deleted", action: .turnOn, needsAttention: true)
        }
        guard s.enabled else { return nil }
        if !signedIn || s.paused == "signed_out" {
            return SyncNotice(
                text: "Sync is paused until you sign in to Skjald Cloud. Meetings here stay as they are.",
                short: "Sync paused: sign in to continue", action: .signIn, needsAttention: true)
        }
        switch s.paused {
        case "revoked":
            return SyncNotice(
                text: "This device was removed from your account, so it no longer syncs. Everything on this phone is kept. Turn sync off here to clear this.",
                short: "Sync stopped: this device was removed", action: .turnOff, needsAttention: true)
        case "frozen":
            return SyncNotice(
                text: "Your plan has ended, so sync is paused. Nothing was removed, here or in Skjald Cloud. Sync continues when a plan is active.",
                short: "Sync paused: your plan has ended", action: .plans, needsAttention: true)
        case "needs_key":
            return SyncNotice(
                text: "Sync needs your recovery code on this phone before it can open your synced meetings. Meetings on this phone are kept.",
                short: "Sync needs your recovery code", action: .recoveryCode, needsAttention: true)
        default: break
        }
        switch s.errorCode {
        case "quota_bytes", "quota_objects":
            return SyncNotice(
                text: "Your synced storage is full. New meetings stay on this phone and nothing was removed.",
                short: "Sync storage is full", action: .plans, needsAttention: true)
        case "device_limit":
            return SyncNotice(
                text: "Your account has the most devices it can have. Remove one in Devices, then try again.",
                short: "Too many devices for sync", action: .devices, needsAttention: true)
        case "upgrade_required":
            return SyncNotice(text: "Update Skjald to keep syncing.", short: "Update Skjald to keep syncing", action: .update, needsAttention: true)
        case "clock_ahead":
            return SyncNotice(
                text: "This phone's clock is ahead of the service. Check the date and time in Settings, then sync again.",
                short: "Check this phone's date and time", needsAttention: true)
        case "no_plan":
            return SyncNotice(text: "Sync needs a Skjald Cloud plan.", short: "Sync needs a plan", action: .plans, needsAttention: true)
        default: break
        }
        if let line = overLine(over: s.hoursOver, cap: s.hoursCap, held: s.heldBack) {
            return SyncNotice(text: line, short: "\(hours(s.hoursOver)) hours over your plan", action: .plans, needsAttention: true)
        }
        if s.needsKeyRecords > 0 {
            return SyncNotice(
                text: "\(s.needsKeyRecords) synced \(s.needsKeyRecords == 1 ? "item needs" : "items need") your recovery code. They are kept and open once the code is entered.",
                short: "Some synced items need your recovery code", action: .recoveryCode, needsAttention: true)
        }
        if s.newerVersionRecords > 0 {
            return SyncNotice(
                text: "Some synced meetings were made with a newer Skjald. Update to see them. They are kept.",
                short: "Update Skjald to see newer meetings", action: .update, needsAttention: true)
        }
        if s.failed > 0 {
            return SyncNotice(
                text: "\(s.failed) \(s.failed == 1 ? "change" : "changes") could not be sent. They stay on this phone and will be tried again.",
                short: "Some changes have not synced yet", transient: true)
        }
        if let code = s.errorCode, ["network", "rate_limited", "sync_unavailable", "database", "service", "other"].contains(code) {
            return SyncNotice(
                text: code == "network" ? "Skjald Cloud could not be reached. Sync tries again by itself." : "Sync could not finish. It tries again by itself.",
                short: "Sync is waiting to retry", transient: true)
        }
        return nil
    }

    /// Home's header line: the short form, and a passing hiccup only once it has lasted a day.
    static func homeLine(_ s: SyncSnapshot, signedIn: Bool, now: Date) -> String? {
        guard let n = notice(s, signedIn: signedIn) else { return nil }
        if n.transient {
            let stale = s.lastSyncedAt.map { now.timeIntervalSince($0) > 86_400 } ?? true
            if !stale { return nil }
        }
        return n.short
    }

    // MARK: Delete my synced copy

    /// Typed to confirm, as "Delete everything" does in Settings > Privacy.
    static let deleteCopyPhrase = "delete synced copy"
    static func deleteCopyPhraseMatches(_ typed: String) -> Bool {
        typed.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == deleteCopyPhrase
    }

    // MARK: Failures of an action the person started

    /// The sentence under a button after enable, restore, revoke or delete failed. `code` is the core's stable word.
    static func failure(code: String, message: String) -> String {
        switch code {
        case "wrong_recovery_code": return "That code does not open your synced data. Check it against where you saved it and try again."
        case "bad_recovery_code": return "That is not a recovery code. Check it and try again."
        case "sign_in_required": return "Sign in to Skjald Cloud first."
        case "no_plan": return "Sync needs a Skjald Cloud plan."
        case "sync_frozen": return "Your plan has ended, so sync is paused. Nothing was removed."
        case "device_limit": return "Your account has the most devices it can have. Remove one in Devices first."
        case "device_revoked": return "This device was removed from your account."
        case "sync_erased": return "The synced copy was deleted. Turn sync on again to start afresh."
        case "network": return "Skjald Cloud could not be reached. Check your connection and try again."
        case "rate_limited", "sync_unavailable": return "Skjald Cloud is busy. Try again in a minute."
        case "upgrade_required": return "Update Skjald to use sync."
        case "needs_key": return "Sync needs your recovery code on this phone."
        case "not_configured": return "Sync is not set up in this build."
        default: return message.isEmpty ? "Sync could not do that. Try again." : message
        }
    }

    /// Whether the failure is best answered with the plan sheet.
    static func offersPlans(code: String) -> Bool { ["no_plan", "sync_frozen", "quota_bytes", "quota_objects"].contains(code) }

    // MARK: Origin and tags

    /// "FROM MAC" for a meeting that came from another device, or nil for a meeting made here.
    static func fromDevice(originId: String?, devices: [String: SyncDeviceInfo]) -> (text: String, spoken: String)? {
        guard let originId, !originId.isEmpty else { return nil }
        guard let d = devices[originId] else { return ("FROM ANOTHER DEVICE", "from another device") }
        let name = d.name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !name.isEmpty, name.count <= 16 { return ("FROM \(name.uppercased())", "from \(name)") }
        switch d.platform {
        case "ios": return ("FROM IPHONE", name.isEmpty ? "from an iPhone" : "from \(name)")
        case "ipados": return ("FROM IPAD", name.isEmpty ? "from an iPad" : "from \(name)")
        case "macos": return ("FROM MAC", name.isEmpty ? "from a Mac" : "from \(name)")
        case "windows": return ("FROM WINDOWS", name.isEmpty ? "from a Windows computer" : "from \(name)")
        default: return ("FROM ANOTHER DEVICE", name.isEmpty ? "from another device" : "from \(name)")
        }
    }

    /// The Session tag after ON DEVICE / CLOUD: only for a meeting the service has acknowledged.
    static func sessionTag(synced: Bool) -> (text: String, spoken: String)? {
        synced ? ("SYNCED", "Synced with your other devices") : nil
    }
}

// MARK: History choice

enum SyncHistory: String, CaseIterable, Equatable {
    case new = "new"
    case last30 = "30d"
    case all = "all"

    /// Wider means more past meetings uploaded.
    var rank: Int { switch self { case .new: return 0; case .last30: return 1; case .all: return 2 } }

    var title: String {
        switch self {
        case .new: return "New meetings only"
        case .last30: return "New meetings and the last 30 days"
        case .all: return "Everything"
        }
    }

    /// What the choice adds, from the core's preview: "84 meetings, about 12 hours".
    static func detail(meetings: Int, hours h: Double, choice: SyncHistory) -> String {
        if choice == .new { return "Meetings you record from now on." }
        if meetings == 0 { return "No past meetings to add." }
        return "\(meetings) \(meetings == 1 ? "meeting" : "meetings"), about \(SyncCopy.hours(h)) \(SyncCopy.hours(h) == "1" ? "hour" : "hours")."
    }

    /// The choices that still widen what was chosen before (the window is never narrowed).
    static func wider(than current: String?) -> [SyncHistory] {
        let rank = SyncHistory(rawValue: current ?? "")?.rank ?? 0
        return allCases.filter { $0.rank > rank }
    }

    static let wifiNote = "Past meetings upload on Wi-Fi only. New ones sync on any connection."
}

// MARK: Setup flow

/// The steps of turning sync on, as a small state machine the sheet draws.
struct SyncSetup: Equatable {
    enum Step: Equatable { case explain, history, working, showCode, enterCode, finished }
    var step: Step = .explain
    var history: SyncHistory = .last30
    var wifiOnly = true
    var typedGroup = ""
    /// Said under the buttons when the last attempt failed.
    var failure: String?
    var failureOffersPlans = false
    /// The service has data and this phone has no key: the recovery code is asked for.
    var secondDevice = false

    mutating func goToHistory() { step = .history; failure = nil }
    mutating func back() { if step == .history { step = .explain } }

    mutating func enableStarted() { step = .working; failure = nil; failureOffersPlans = false }

    /// The result of `sync_enable`.
    mutating func enableFinished(needsRecoveryCode: Bool, newRecoveryCode: Bool) {
        failure = nil
        if needsRecoveryCode { secondDevice = true; step = .enterCode }
        else if newRecoveryCode { step = .showCode }
        else { step = .finished }
    }

    mutating func enableFailed(code: String, message: String) {
        failure = SyncCopy.failure(code: code, message: message)
        failureOffersPlans = SyncCopy.offersPlans(code: code)
        // A wrong code stays on the code screen; anything else returns to the screen the person was on.
        step = secondDevice ? .enterCode : .history
    }

    /// A first-device code is saved only once the first group is typed back.
    func canFinishCode(code: String) -> Bool { RecoveryCodeInput.confirmsSaved(typed: typedGroup, code: code) }

    mutating func codeSaved() { step = .finished; typedGroup = "" }

    /// The sheet may be pulled down only when nothing is half done: never while the code is on screen or work runs.
    var canDismissByGesture: Bool { step == .explain || step == .history || step == .enterCode || step == .finished }
}

// MARK: When it runs

enum SyncTrigger: Equatable {
    case launch, foreground, recordingSaved, edit, background, manual
}

/// When to run a pass. Pure, so the debounce, the recording guard and the backoff are checked on the Mac.
enum SyncSchedule {
    struct Gate: Equatable {
        var flagOn: Bool
        var enabled: Bool
        var paused: String?
        var recording: Bool
    }

    enum Decision: Equatable {
        case run
        /// Try again no sooner than this many seconds from now.
        case wait(TimeInterval)
        case skip
    }

    static func debounce(_ trigger: SyncTrigger) -> TimeInterval {
        switch trigger {
        case .edit: return 5
        case .recordingSaved: return 10
        default: return 0
        }
    }

    /// Seconds to wait after the nth failure in a row: 30 s, 1 min, 2 min ... at most 15 min.
    static func backoff(failures: Int) -> TimeInterval {
        guard failures > 0 else { return 0 }
        return min(900, 30 * pow(2, Double(min(failures, 6) - 1)))
    }

    static let minimumForegroundGap: TimeInterval = 60

    /// Whether a pass may start now.
    /// - Nothing runs with the flag off or sync off.
    /// - Nothing runs while a recording is going: it would compete with the take for the disk, the CPU and the
    ///   network, and the take matters more. It waits (the end of the recording triggers a pass).
    /// - A pause that needs the person (revoked, erased, needs a key, signed out) stops every automatic pass; only a
    ///   manual one tries again. A plan lapse (frozen) still pulls, so launch, foreground and background run but edits don't.
    /// - After failures the next automatic pass waits out the backoff.
    static func decide(_ trigger: SyncTrigger, gate: Gate, now: Date, lastRun: Date?, lastFailure: Date?, failures: Int) -> Decision {
        guard gate.flagOn, gate.enabled else { return .skip }
        if trigger == .manual { return gate.recording ? .wait(15) : .run }
        if gate.recording { return .wait(15) }
        switch gate.paused {
        case "revoked", "erased", "needs_key", "signed_out": return .skip
        case "frozen":
            if trigger == .edit || trigger == .recordingSaved { return .skip }
        default: break
        }
        if let lastFailure, failures > 0 {
            let remaining = backoff(failures: failures) - now.timeIntervalSince(lastFailure)
            if remaining > 0 { return .wait(remaining) }
        }
        if trigger == .foreground, let lastRun, now.timeIntervalSince(lastRun) < minimumForegroundGap {
            return .wait(minimumForegroundGap - now.timeIntervalSince(lastRun))
        }
        return .run
    }

    /// Whether a finished pass counts as a failure for the backoff.
    static func isFailure(errorCode: String?) -> Bool {
        guard let code = errorCode else { return false }
        return !["sign_in_required", "not_enabled"].contains(code)
    }

    /// The seconds a background pass may take: BGAppRefreshTask gives about 30, and the core stops cleanly at the budget.
    static let backgroundBudget: UInt32 = 20
    /// Earliest start for the next background pass.
    static let backgroundInterval: TimeInterval = 30 * 60
}
