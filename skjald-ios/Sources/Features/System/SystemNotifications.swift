import Foundation
import UIKit
import UserNotifications

extension Notification.Name {
    /// Posted when a setting the reminders depend on changed (the reminder lead, the calendars).
    static let skjaldRemindersChanged = Notification.Name("skjald.remindersChanged")
}

/// Local notifications: meeting reminders scheduled ahead, "outcome is ready", "import finished" and
/// "recording paused by a call". Web: lib/calendarReminders.ts (scheduling), notifications/outcome_ready.rs
/// and notifications/events.rs (copy and rules). The pure parts (what to schedule, the copy) are in
/// `SystemReminderPlanner.swift` and tested on the Mac; this file talks to UserNotifications.
///
/// Nothing here asks for permission: onboarding does. Without it every call quietly does nothing.
@MainActor
enum SystemNotifications {
    static let outcomeKind = "outcome_ready"
    static let importKind = "import_finished"
    static let pausedIdentifier = "recording-paused-by-call"

    private static var center: UNUserNotificationCenter { .current() }

    // MARK: Categories

    /// Both reminder variants offer Record / Not now (the title of an action is fixed per category,
    /// so the call and the room variants are two categories with the same action ids); the outcome
    /// notification offers Open. iOS keeps only the categories from the latest registration, so all of
    /// them are registered together.
    static func registerCategories() {
        let record = UNNotificationAction(identifier: SystemReminderPlanner.actionRecord, title: "Record", options: [.foreground])
        let dismiss = UNNotificationAction(identifier: SystemReminderPlanner.actionDismiss, title: "Not now", options: [])
        let open = UNNotificationAction(identifier: SystemOutcomeCopy.openAction, title: "Open", options: [.foreground])
        center.setNotificationCategories([
            UNNotificationCategory(identifier: SystemReminderPlanner.categoryCall, actions: [record, dismiss], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: SystemReminderPlanner.categoryRoom, actions: [record, dismiss], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: SystemOutcomeCopy.openCategory, actions: [open], intentIdentifiers: [], options: []),
        ])
    }

    // MARK: Permission

    static func allowed() async -> Bool {
        switch await center.notificationSettings().authorizationStatus {
        case .authorized, .provisional, .ephemeral: return true
        default: return false
        }
    }

    static var appIsInFront: Bool { UIApplication.shared.applicationState == .active }

    // MARK: Meeting reminders

    /// Makes the pending reminders equal what should be pending now: one per calendar event at the
    /// chosen lead time, 48 hours ahead at most, 60 at most, soonest first. Safe to call often (it
    /// diffs against what is pending); called on open, foreground, a changed setting and a changed
    /// calendar. Returns how many are pending afterwards (for the debug log).
    @discardableResult
    static func refreshReminders(core: SkjaldCore, now: Date = Date()) async -> Int {
        let lead = SystemReminderPlanner.leadMinutes(core.notificationPrefs().reminder)
        // The background refresh has no core: it uses the lead time last seen here.
        SystemBackgroundRefresh.storedLead = lead
        let count = await syncReminders(lead: lead, now: now)
        SystemBackgroundRefresh.schedule()
        return count
    }

    /// The scheduling itself, given the lead time (nil = reminders off). Also what the background
    /// refresh runs.
    @discardableResult
    static func syncReminders(lead: Int?, now: Date = Date()) async -> Int {
        let pending = await center.pendingNotificationRequests()
        let pendingIds = Set(pending.map(\.identifier))

        guard await allowed(), let lead else {
            // Off (or refused): take down what was scheduled earlier.
            let ours = pendingIds.filter(SystemReminderSync.owns)
            if !ours.isEmpty { center.removePendingNotificationRequests(withIdentifiers: Array(ours)) }
            return 0
        }

        let reader = AppleCalendarReader()
        let until = now.addingTimeInterval(SystemReminderPlanner.horizon + Double(lead) * 60)
        let events = reader.events(from: now, to: until, limit: SystemReminderPlanner.fetchLimit).map {
            SystemReminderEvent(summary: $0.title, start: $0.start, meetingLink: $0.meetingLink,
                                id: $0.id, source: $0.source, attendees: $0.attendees)
        }
        let planned = SystemReminderPlanner.plan(events: events, leadMinutes: lead, now: now)
        let diff = SystemReminderSync.diff(desired: planned, pendingIds: pendingIds)

        if !diff.toCancel.isEmpty { center.removePendingNotificationRequests(withIdentifiers: diff.toCancel) }
        for reminder in diff.toAdd {
            let content = UNMutableNotificationContent()
            content.title = reminder.title
            content.body = reminder.body
            content.sound = .default
            content.categoryIdentifier = reminder.category
            content.userInfo = reminder.extra
            // An interval from now rather than calendar components: right whatever the time zone does.
            let interval = max(1, reminder.fireAt.timeIntervalSince(Date()))
            let request = UNNotificationRequest(
                identifier: reminder.identifier, content: content,
                trigger: UNTimeIntervalNotificationTrigger(timeInterval: interval, repeats: false))
            do { try await center.add(request) } catch { NSLog("[SystemNotifications] could not schedule \(reminder.identifier): \(error)") }
        }
        return planned.count
    }

    // MARK: Outcome ready, import finished, paused

    /// "<title> is written up", with the counts. Only while the app is not in front (in front, the
    /// screen already says it), and only when Settings > Notifications > Write-up is ready is on.
    static func postOutcomeReady(core: SkjaldCore, meetingId: String) async {
        guard !appIsInFront, core.notificationPrefs().writeUpReady, await allowed() else { return }
        guard let session = try? await core.session(meetingId: meetingId) else { return }
        let copy = SystemOutcomeCopy.compose(title: session.title, decisions: session.outcome.decisions.count, actions: session.outcome.actions.count,
                                              sensitive: session.sensitive)
        await post(identifier: "outcome-\(meetingId)", title: copy.title, body: copy.body,
                   category: SystemOutcomeCopy.openCategory, userInfo: ["kind": outcomeKind, "meetingId": meetingId])
    }

    static func postImportFinished(core: SkjaldCore, meetingId: String, title: String) async {
        guard !appIsInFront, core.notificationPrefs().importFinished, await allowed() else { return }
        let copy = SystemOutcomeCopy.importFinished(title: title)
        await post(identifier: "import-\(meetingId)", title: copy.title, body: copy.body,
                   category: nil, userInfo: ["kind": importKind, "meetingId": meetingId])
    }

    /// A call paused the take while Skjald is behind it: "Recording paused by a call".
    static func postPausedByCall(core: SkjaldCore) async {
        guard !appIsInFront, core.notificationPrefs().recordingPaused, await allowed() else { return }
        await post(identifier: pausedIdentifier, title: SystemOutcomeCopy.pausedByCallTitle, body: SystemOutcomeCopy.pausedByCallBody,
                   category: nil, userInfo: ["kind": "recording_paused"])
    }

    static let watchWaitingIdentifier = "watch-recording-waiting"

    /// A recording from the watch is on the phone but cannot be turned into a transcript while the app is
    /// behind the lock screen (iOS refuses the GPU then). It is finished the moment the app is opened.
    static func postWatchRecordingWaiting() async {
        guard !appIsInFront, await allowed() else { return }
        await post(identifier: watchWaitingIdentifier, title: "Your watch recording is here",
                   body: "Open Skjald and it is written up for you.", category: nil, userInfo: ["kind": "watch_waiting"])
    }

    static func clearWatchWaiting() {
        center.removeDeliveredNotifications(withIdentifiers: [watchWaitingIdentifier])
    }

    static func clearPausedByCall() {
        center.removeDeliveredNotifications(withIdentifiers: [pausedIdentifier])
    }

    private static func post(identifier: String, title: String, body: String, category: String?, userInfo: [String: String]) async {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        if let category { content.categoryIdentifier = category }
        content.userInfo = userInfo
        let request = UNNotificationRequest(identifier: identifier, content: content, trigger: nil)
        do { try await center.add(request) } catch { NSLog("[SystemNotifications] could not post \(identifier): \(error)") }
    }
}
