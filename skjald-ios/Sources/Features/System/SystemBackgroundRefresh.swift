import BackgroundTasks
import Foundation

/// Background refresh of the meeting reminders (iOS `BGAppRefreshTask`): narrows the gap when the
/// app has not been opened for a while, it does not close it. iOS decides if and when the task runs
/// (a few times a day at best; not with Low Power Mode, Background App Refresh off, or after a
/// force-quit), so an event added to the calendar while Skjald is closed may still wait for the next
/// open. The task reads the next 48 hours from EventKit and diffs against what is pending, exactly as
/// the foreground refresh does (`SystemNotifications.syncReminders`); it needs no webview and no core,
/// only the lead time the foreground refresh last saw (kept in UserDefaults).
///
/// Unverified on a device. To trigger a run, pause in Xcode's debugger and run:
///   e -l objc -- (void)[[BGTaskScheduler sharedScheduler] _simulateLaunchForTaskWithIdentifier:@"skjald.vaerksted.ai.native.refresh"]
enum SystemBackgroundRefresh {
    static let identifier = "skjald.vaerksted.ai.native.refresh"
    static let leadKey = "skjald.reminders.lead"
    static let lastRunKey = "skjald.reminders.lastRefresh"
    /// Ask for a run at least this far ahead; iOS treats it as a floor, not a time.
    static let interval: TimeInterval = 2 * 60 * 60

    /// Must run before the app finishes launching (SkjaldApp.init).
    static func register() {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: nil) { task in
            guard let task = task as? BGAppRefreshTask else { task.setTaskCompleted(success: false); return }
            handle(task)
        }
    }

    /// The lead time (minutes) the foreground refresh last used, or nil when reminders are off.
    static var storedLead: Int? {
        get { UserDefaults.standard.object(forKey: leadKey) as? Int }
        set { UserDefaults.standard.set(newValue, forKey: leadKey) }
    }

    /// Asks iOS for the next run. Called after a foreground refresh and when the app goes to the background.
    static func schedule() {
        guard storedLead != nil else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier)
            return
        }
        let request = BGAppRefreshTaskRequest(identifier: identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: interval)
        do { try BGTaskScheduler.shared.submit(request) } catch { NSLog("[SystemBackgroundRefresh] could not schedule: \(error)") }
    }

    /// Whichever of "done" and "expired" comes first completes the task; the other does nothing.
    private final class Completion: @unchecked Sendable {
        private let lock = NSLock()
        private var claimed = false
        func claim() -> Bool { lock.lock(); defer { lock.unlock() }; if claimed { return false }; claimed = true; return true }
    }

    private static func handle(_ task: BGAppRefreshTask) {
        schedule()  // the next one, first: a run that is cut short must not end the chain
        let finished = Completion()
        let work = Task { @MainActor in
            let count = await SystemNotifications.syncReminders(lead: storedLead)
            UserDefaults.standard.set("\(Date().timeIntervalSince1970):\(count)", forKey: lastRunKey)
            if finished.claim() { task.setTaskCompleted(success: true) }
        }
        task.expirationHandler = {
            work.cancel()
            if finished.claim() { task.setTaskCompleted(success: false) }
        }
    }
}
