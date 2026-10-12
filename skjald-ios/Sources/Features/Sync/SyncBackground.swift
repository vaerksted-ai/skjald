import BackgroundTasks
import Foundation
import UIKit

/// Sync in the background: a `BGAppRefreshTask` runs one time-boxed pass (`sync_background`) while the app is not in
/// front, in the style of `CloudBackgroundPoll`.
///
/// HONESTLY: iOS decides if and when it runs (a few times a day at best; not with Low Power Mode, Background App
/// Refresh off, or after a force quit), so this narrows the gap and does not close it; the foreground passes are what
/// keep devices close. UNVERIFIED on a device. A pass that runs out of time is safe: every step is one transaction and
/// the next pass continues where it stopped. Nothing is registered, scheduled or run unless `SettingsFlags.sync` is on
/// AND the person turned sync on.
///
/// Never while a recording is going: the task ends at once and asks for a later start. The take comes first.
enum SyncBackground {
    static let taskIdentifier = "skjald.vaerksted.ai.sync"  // also in Resources/Info.plist BGTaskSchedulerPermittedIdentifiers
    private static let enabledKey = "skjald.native.sync.enabled"

    private static var registered = false
    private static var provider: (() async throws -> SkjaldCore)?
    private static let lock = NSLock()
    private static let meter = NetworkMeter()

    /// Mirror of "sync is on", so the task can be scheduled without opening the database. Not a secret.
    static func setEnabled(_ on: Bool) {
        guard SettingsFlags.sync else { return }
        UserDefaults.standard.set(on, forKey: enabledKey)
        if on { scheduleNext() } else { BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: taskIdentifier) }
    }

    private static var wanted: Bool { SettingsFlags.sync && UserDefaults.standard.bool(forKey: enabledKey) }

    /// Before the app finishes launching (`App.init`): BGTaskScheduler requires it. Does nothing with the flag off.
    static func register(coreProvider: @escaping () async throws -> SkjaldCore) {
        guard SettingsFlags.sync else { return }
        lock.lock()
        if registered { lock.unlock(); return }
        registered = true
        provider = coreProvider
        lock.unlock()
        meter.start()
        let ok = BGTaskScheduler.shared.register(forTaskWithIdentifier: taskIdentifier, using: nil) { task in
            guard let task = task as? BGAppRefreshTask else { task.setTaskCompleted(success: false); return }
            handle(task)
        }
        if !ok { NSLog("[skjald-sync] BGTaskScheduler.register refused \(taskIdentifier)") }
        NotificationCenter.default.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil) { _ in scheduleNext() }
    }

    static func scheduleNext() {
        guard wanted else { return }
        let request = BGAppRefreshTaskRequest(identifier: taskIdentifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: SyncSchedule.backgroundInterval)
        do { try BGTaskScheduler.shared.submit(request) } catch {
            // Expected on the Simulator, with Background App Refresh off, or too many pending requests.
            NSLog("[skjald-sync] could not schedule: \(error)")
        }
    }

    private static func handle(_ task: BGAppRefreshTask) {
        scheduleNext()  // chain first so an expiry does not end the series
        let finish = Once { success in task.setTaskCompleted(success: success) }
        let work = Task {
            guard wanted, let provider, let core = try? await provider() else { finish(true); return }
            let recording = await MainActor.run { RecordingModel.shared.phase != .idle }
            let status = await core.syncStatus()
            let gate = SyncSchedule.Gate(flagOn: SettingsFlags.sync, enabled: status.enabled, paused: status.paused, recording: recording)
            guard SyncSchedule.decide(.background, gate: gate, now: Date(), lastRun: nil, lastFailure: nil, failures: 0) == .run else {
                finish(true)
                return
            }
            let view = await core.syncBackground(metered: meter.isMetered, budgetSeconds: SyncSchedule.backgroundBudget)
            if view.applied > 0 || view.deleted > 0 { NotificationCenter.default.post(name: .skjaldLifecycleChangedData, object: nil) }
            finish(view.errorCode == nil)
        }
        // The core stops itself at its budget; if the system's time runs out first, say so once and stop waiting.
        task.expirationHandler = { work.cancel(); finish(false) }
    }

    /// `setTaskCompleted` may be called once: whichever of the work and the expiry comes first.
    private final class Once: @unchecked Sendable {
        private let lock = NSLock()
        private var done = false
        private let body: (Bool) -> Void
        init(_ body: @escaping (Bool) -> Void) { self.body = body }
        func callAsFunction(_ success: Bool) {
            lock.lock(); let first = !done; done = true; lock.unlock()
            if first { body(success) }
        }
    }
}
