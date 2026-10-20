import Foundation
import Network
import SwiftUI
import UIKit

/// Sync (T-28), the app's side: what the screens read, what they ask for, and when a pass runs.
///
/// Everything here is inert unless `SettingsFlags.sync` is true AND the person turned sync on: with the flag off none
/// of it is called (no key store is registered, no task is registered, no pass runs, `marks` stays empty), so the app
/// behaves exactly as before. The rules (what to say, when to run) are `SyncRules.swift`; the engine is the Rust
/// core's (`sync_*` in skjald-ffi).
@MainActor
final class SyncModel: ObservableObject {
    static let shared = SyncModel()

    /// Where the core stands (from this device's own records; no network).
    @Published private(set) var snapshot = SyncSnapshot()
    /// Signed in to Skjald Cloud, as the core knows it.
    @Published private(set) var signedIn = false
    /// A pass is running.
    @Published private(set) var running = false
    /// Meetings that came from another device or that the service acknowledged.
    @Published private(set) var marks: [String: SyncMeetingMark] = [:]
    /// The devices on the account as last fetched (names for Home's FROM tag).
    @Published private(set) var devices: [String: SyncDeviceInfo] = [:]
    /// The recovery code was made but never confirmed as saved.
    @Published private(set) var codeUnconfirmed: Bool

    private var core: SkjaldCore?
    private var coreProvider: (() async throws -> SkjaldCore)?
    private var configured = false
    private var eventsTask: Task<Void, Never>?
    private var pending: Task<Void, Never>?
    private var lastRun: Date?
    private var lastFailure: Date?
    private var failures = 0
    private var lastDeviceFetch: Date?
    private let meter = NetworkMeter()

    private enum Keys {
        static let devices = "skjald.sync.devices"
        static let codeUnconfirmed = "skjald.sync.codeUnconfirmed"
    }

    private init() {
        codeUnconfirmed = UserDefaults.standard.bool(forKey: Keys.codeUnconfirmed)
        if let data = UserDefaults.standard.data(forKey: Keys.devices),
           let saved = try? JSONDecoder().decode([String: SyncDeviceInfo].self, from: data) {
            devices = saved
        }
    }

    var isOn: Bool { SettingsFlags.sync && snapshot.enabled }

    // MARK: Start

    /// The core was just opened. With the flag off this does nothing at all.
    func coreOpened(_ core: SkjaldCore, dataRoot: URL, provider: @escaping () async throws -> SkjaldCore) {
        guard SettingsFlags.sync, !configured else { return }
        configured = true
        self.core = core
        coreProvider = provider
        // The Keychain-backed key store and this install's name, before anything else asks the engine for a key.
        syncSetKeyStore(store: KeychainSyncKeyStore.makeDefault())
        syncConfigure(
            deviceName: UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone",
            platform: UIDevice.current.userInterfaceIdiom == .pad ? "ipados" : "ios",
            appVersion: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0",
            recordingsRoots: [dataRoot.appendingPathComponent("skjald-recordings", isDirectory: true).path])
        // The core refuses the wider history choices unless this is on (off by default).
        Task { try? await core.syncSetHistoryOptions(enabled: SettingsFlags.syncHistory) }
        eventsTask = Task { [weak self] in
            for await event in CoreEvents.shared.stream() {
                // A finished take, import, outcome or recovered recording is something new to send.
                if ["outcome-written", "import-complete", "recording-recovered"].contains(event.name) {
                    self?.trigger(.recordingSaved)
                }
            }
        }
        meter.start()
        Task {
            await refresh()
            trigger(.launch)
        }
    }

    func becameActive() {
        guard SettingsFlags.sync else { return }
        Task { await refresh() }
        trigger(.foreground)
    }

    private func openCore() async -> SkjaldCore? {
        if let core { return core }
        core = try? await coreProvider?()
        return core
    }

    // MARK: State

    func refresh() async {
        guard SettingsFlags.sync, let core = await openCore() else { return }
        let s = await core.syncStatus()
        snapshot = SyncSnapshot(
            enabled: s.enabled, paused: s.paused, lastSyncedAt: s.lastSyncedAt.flatMap(Formatting.date),
            pending: Int(s.pendingChanges), failed: Int(s.failedChanges), devices: Int(s.devices),
            hoursUsed: s.hoursUsed, hoursCap: s.hoursCap.map(Int.init), hoursOver: s.hoursOver,
            heldBack: Int(s.heldBackMeetings), needsKeyRecords: Int(s.needsKeyRecords),
            newerVersionRecords: Int(s.newerVersionRecords), history: s.history, errorCode: s.errorCode, error: s.error)
        signedIn = await core.cloudStatus().signedIn
        SyncBackground.setEnabled(s.enabled)
        if s.enabled {
            let list = await core.syncMeetingMarks()
            marks = Dictionary(list.map { ($0.meetingId, $0) }, uniquingKeysWith: { _, new in new })
            if list.contains(where: { m in m.originDeviceId.map { devices[$0] == nil } ?? false }) { await fetchDevicesIfDue(core) }
        } else if !marks.isEmpty {
            marks = [:]
        }
    }

    /// Names for Home's FROM tag. At most every ten minutes, and only while signed in.
    private func fetchDevicesIfDue(_ core: SkjaldCore) async {
        guard signedIn, lastDeviceFetch.map({ Date().timeIntervalSince($0) > 600 }) ?? true else { return }
        lastDeviceFetch = Date()
        _ = try? await loadDevices(core)
    }

    /// The tag Home draws for a meeting, or nil for one made on this device.
    func fromDevice(for meetingId: String) -> (text: String, spoken: String)? {
        guard isOn else { return nil }
        return SyncCopy.fromDevice(originId: marks[meetingId]?.originDeviceId, devices: devices)
    }

    func isSynced(_ meetingId: String) -> Bool { isOn && marks[meetingId]?.synced == true }

    /// The notice for the Sync block and, shortened, for Home.
    var notice: SyncNotice? { SettingsFlags.sync ? SyncCopy.notice(snapshot, signedIn: signedIn) : nil }
    var homeLine: String? { SettingsFlags.sync ? SyncCopy.homeLine(snapshot, signedIn: signedIn, now: Date()) : nil }

    // MARK: When it runs

    /// Asks for a pass. Edits and saved recordings are debounced into one; the schedule decides the rest.
    func trigger(_ trigger: SyncTrigger) {
        guard SettingsFlags.sync, configured else { return }
        pending?.cancel()
        let delay = SyncSchedule.debounce(trigger)
        pending = Task { [weak self] in
            if delay > 0 { try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000)) }
            guard !Task.isCancelled else { return }
            await self?.attempt(trigger)
        }
    }

    /// Called after something the person changed in a meeting (title, tick, tag, note, a corrected line, a name).
    func edited() { trigger(.edit) }

    private func attempt(_ trigger: SyncTrigger) async {
        await refresh()
        let gate = SyncSchedule.Gate(
            flagOn: SettingsFlags.sync, enabled: snapshot.enabled, paused: snapshot.paused,
            recording: RecordingModel.shared.phase != .idle)
        switch SyncSchedule.decide(trigger, gate: gate, now: Date(), lastRun: lastRun, lastFailure: lastFailure, failures: failures) {
        case .skip: return
        case .wait(let seconds):
            // Try again by itself: after the recording, or once the backoff has passed.
            pending = Task { [weak self] in
                try? await Task.sleep(nanoseconds: UInt64(max(1, seconds) * 1_000_000_000))
                guard !Task.isCancelled else { return }
                await self?.attempt(trigger)
            }
        case .run: await runPass()
        }
    }

    private func runPass() async {
        guard let core = await openCore(), !running else { return }
        running = true
        defer { running = false }
        let view = await core.syncNow(metered: meter.isMetered)
        if view.busy { return }
        lastRun = Date()
        if SyncSchedule.isFailure(errorCode: view.errorCode) {
            failures += 1
            lastFailure = Date()
        } else {
            failures = 0
            lastFailure = nil
        }
        await refresh()
        // What arrived changes Home.
        if view.applied > 0 || view.deleted > 0 || view.restored > 0 { NotificationCenter.default.post(name: .skjaldLifecycleChangedData, object: nil) }
        // A transient failure comes back by itself, after the backoff.
        if failures > 0, let code = view.errorCode, ["network", "rate_limited", "sync_unavailable", "database", "service", "other"].contains(code) {
            trigger(.foreground)
        }
    }

    // MARK: Actions the screens call

    struct Failure: Error, Equatable { var code: String; var message: String; var text: String { SyncCopy.failure(code: code, message: message) } }

    private func failure(_ error: Error) -> Failure {
        if case SyncFfiError.Sync(let code, let message) = error { return Failure(code: code, message: message) }
        return Failure(code: "other", message: String(describing: error))
    }

    private func requireCore() async throws -> SkjaldCore {
        guard let core = await openCore() else { throw Failure(code: "not_configured", message: "") }
        return core
    }

    /// Turns sync on. The result says whether a recovery code must be shown (first device) or asked for.
    func enable(history: SyncHistory, wifiOnly: Bool, recoveryCode: String?) async throws -> SyncEnableResult {
        let core = try await requireCore()
        do {
            // Without `SettingsFlags.syncHistory` only meetings recorded from now on sync, whatever was asked.
            let result = try await core.syncEnable(historyChoice: (SettingsFlags.syncHistory ? history : .new).rawValue, wifiOnlyBackfill: wifiOnly, recoveryCode: recoveryCode)
            if result.newRecoveryCode != nil { setCodeUnconfirmed(true) }
            await refresh()
            if result.enabled { trigger(.manual) }
            return result
        } catch {
            throw failure(error)
        }
    }

    /// Turns sync off here. Meetings on this phone are never touched; with `deleteSyncedCopy` the copy in Skjald
    /// Cloud is erased first (and if that fails, nothing changes).
    func disable(deleteSyncedCopy: Bool) async throws {
        let core = try await requireCore()
        do { try await core.syncDisable(deleteSyncedCopy: deleteSyncedCopy) } catch { throw failure(error) }
        pending?.cancel()
        failures = 0; lastFailure = nil
        marks = [:]
        if deleteSyncedCopy { setCodeUnconfirmed(false) }
        forgetDevices()
        await refresh()
    }

    func loadDevices(_ core: SkjaldCore? = nil) async throws -> [SyncDeviceView] {
        let core = try await { () async throws -> SkjaldCore in if let core { return core }; return try await requireCore() }()
        do {
            let list = try await core.syncDevices()
            devices = Dictionary(list.map { ($0.id, SyncDeviceInfo(id: $0.id, name: $0.name, platform: $0.platform)) }, uniquingKeysWith: { _, new in new })
            if let data = try? JSONEncoder().encode(devices) { UserDefaults.standard.set(data, forKey: Keys.devices) }
            return list
        } catch { throw failure(error) }
    }

    func revoke(deviceId: String) async throws {
        let core = try await requireCore()
        do { try await core.syncRevokeDevice(deviceId: deviceId) } catch { throw failure(error) }
        await refresh()
    }

    /// A new recovery code (the old one stops working). Show it once.
    func makeRecoveryCode() async throws -> String {
        let core = try await requireCore()
        do {
            let code = try await core.syncCreateRecoveryCode()
            setCodeUnconfirmed(true)
            return code
        } catch { throw failure(error) }
    }

    func restore(code: String) async throws {
        let core = try await requireCore()
        do { try await core.syncRestoreWithCode(code: code) } catch { throw failure(error) }
        await refresh()
        trigger(.manual)
    }

    func preview(_ history: SyncHistory) async -> SyncHistoryPreview? {
        guard let core = await openCore() else { return nil }
        return try? await core.syncHistoryPreview(historyChoice: history.rawValue)
    }

    func extendHistory(to history: SyncHistory) async throws {
        let core = try await requireCore()
        do { try await core.syncExtendHistory(historyChoice: history.rawValue) } catch { throw failure(error) }
        await refresh()
        trigger(.manual)
    }

    /// The person signed out of Skjald Cloud: one pass lets the core record the pause, and nothing more is sent.
    func signedOut() async {
        guard SettingsFlags.sync, snapshot.enabled else { return }
        await attemptManualPass()
    }

    func syncNowByHand() { trigger(.manual) }
    private func attemptManualPass() async { await attempt(.manual) }

    func codeConfirmed() { setCodeUnconfirmed(false) }

    private func setCodeUnconfirmed(_ value: Bool) {
        codeUnconfirmed = value
        UserDefaults.standard.set(value, forKey: Keys.codeUnconfirmed)
    }

    private func forgetDevices() {
        devices = [:]
        UserDefaults.standard.removeObject(forKey: Keys.devices)
        lastDeviceFetch = nil
    }
}

/// Is the connection one a big upload should avoid (cellular, or Low Data Mode)? The core holds the first upload of
/// history back on a metered connection when the person chose Wi-Fi only.
final class NetworkMeter: @unchecked Sendable {
    private let monitor = NWPathMonitor()
    private let lock = NSLock()
    private var metered = false
    private var started = false

    var isMetered: Bool { lock.lock(); defer { lock.unlock() }; return metered }

    func start() {
        lock.lock(); defer { lock.unlock() }
        guard !started else { return }
        started = true
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            self.lock.lock(); self.metered = path.isExpensive || path.isConstrained; self.lock.unlock()
        }
        monitor.start(queue: DispatchQueue(label: "skjald.sync.network", qos: .utility))
    }
}
