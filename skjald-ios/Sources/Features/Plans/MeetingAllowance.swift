import Foundation
import Security

/// Where the meeting ledger is kept: this phone's own Keychain with iCloud sync off, so it survives a reinstall on the same
/// phone and needs no Skjald sign-in. It does not follow the Apple Account to another device. The rules are `MeetingRules`
/// (pure, tested by `scripts/test-plans.sh`); this file is only the storage and the one object the gate asks.
protocol MeetingLedgerStoring {
    func load() -> MeetingLedger
    func save(_ ledger: MeetingLedger)
}

/// The ledger as one item in this phone's own Keychain: iCloud sync OFF (not `kSecAttrSynchronizable`), `AfterFirstUnlock`
/// so a recording the Watch sends in while the phone is locked is still counted, and `ThisDeviceOnly` so it never leaves the
/// phone or enters a backup. It holds counts and dates only: no title, no audio, no text, and no Skjald account is needed.
/// The Keychain outlives a reinstall, so the free meetings are once per device, not once per Apple account (a second phone
/// has its own; the CTO accepted that at this price). A copy in the app's defaults stands in for a build with no usable Keychain
/// (an unsigned Simulator build); both are read and merged, taking whichever has used the most, so neither can hand
/// meetings back. Turning iCloud sync on later needs the CPO's yes and a privacy policy line first.
final class KeychainMeetingLedger: MeetingLedgerStoring {
    private let service = "skjald.vaerksted.ai.meetings"
    private let account = "ledger"
    private let defaultsKey = "meetingLedger"

    private func match() -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    func load() -> MeetingLedger {
        keychainCopy().merged(with: defaultsCopy())
    }

    func save(_ ledger: MeetingLedger) {
        // Never write less than what is already kept.
        let merged = ledger.merged(with: load())
        guard let data = try? JSONEncoder().encode(merged) else { return }
        UserDefaults.standard.set(data, forKey: defaultsKey)
        let update = SecItemUpdate(match() as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        guard update == errSecItemNotFound else {
            if update != errSecSuccess { NSLog("[skjald-meetings] keychain update failed: \(update)") }
            return
        }
        var add = match()
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        add[kSecValueData as String] = data
        let status = SecItemAdd(add as CFDictionary, nil)
        if status != errSecSuccess { NSLog("[skjald-meetings] keychain add failed: \(status)") }
    }

    private func keychainCopy() -> MeetingLedger {
        var query = match()
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return MeetingLedger() }
        return (try? JSONDecoder().decode(MeetingLedger.self, from: data)) ?? MeetingLedger()
    }

    private func defaultsCopy() -> MeetingLedger {
        guard let data = UserDefaults.standard.data(forKey: defaultsKey) else { return MeetingLedger() }
        return (try? JSONDecoder().decode(MeetingLedger.self, from: data)) ?? MeetingLedger()
    }
}

/// The one question every way of starting a meeting asks first: may the next take start? A take from the Record
/// pill, an imported file and the Apple Watch all go through `check()`, and a meeting is counted with `countSaved()`
/// only once it is saved, so a take that is discarded or fails never uses one up.
///
/// The gate only decides about the next take. It never touches a recording that already exists: `countSaved()` runs for
/// every saved meeting, even past the limit (a Watch recording made offline arrives late), and nothing here deletes or
/// holds back audio.
@MainActor
final class MeetingAllowance: ObservableObject {
    static let shared = MeetingAllowance()

    /// What the last check found: shown as "meetings left" on the record screen.
    @Published private(set) var gate: MeetingGate = .open(left: nil, resets: nil)
    /// Why the paywall was opened by the gate (it preselects Minimum, or the plan one step up from `blockedTier`); nil when it
    /// was opened by choice (Settings, "See plans").
    @Published private(set) var blockedReason: MeetingGate.Reason?
    /// The paid plan whose month was used up when the gate opened the paywall; nil after the free meetings.
    @Published private(set) var blockedTier: SkjaldTier?

    private let store: MeetingLedgerStoring

    init(store: MeetingLedgerStoring = KeychainMeetingLedger()) {
        self.store = store
    }

    /// Whether the next take may start, under the plan StoreKit reports now.
    @discardableResult
    func check(now: Date = Date()) async -> MeetingGate {
        let plan = await PlanModel.shared.currentPlan()
        let found = MeetingRules.gate(plan: plan, ledger: store.load(), now: now)
        gate = found
        return found
    }

    /// A meeting was saved: it counts now. The Watch is told, since it cannot start a take the phone would refuse.
    func countSaved(now: Date = Date()) async {
        let plan = await PlanModel.shared.currentPlan()
        store.save(MeetingRules.recordSaved(store.load(), plan: plan, now: now))
        await check(now: now)
        await WatchConnection.shared.pushContext()
    }

    /// "View plans" on the gate's dialog: the plan sheet opens for this reason.
    func openPlans(for reason: MeetingGate.Reason) {
        blockedReason = reason
        if case .blocked(_, _, let tier) = gate { blockedTier = tier }
    }

    /// The plan sheet has closed: it was only for that reason while it was open.
    func clearBlockedReason() { blockedReason = nil; blockedTier = nil }
}
