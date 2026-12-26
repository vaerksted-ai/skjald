import Combine
import SwiftUI
import UIKit
import UserNotifications

/// Wires the system into the app: what a Live Activity Stop, a Shortcut, the Record control, a
/// reminder's Record button and an "outcome is ready" tap ask for; keeps the Live Activity in step
/// with the recording; and schedules the meeting reminders. Mounted once at the app root with
/// `.systemIntegration()` (SkjaldApp).
///
/// The recording state lives in `RecordingModel`, which this only observes (Combine on its published
/// properties), so the recording screens need no knowledge of any of it.
@MainActor
final class SystemCoordinator: NSObject {
    static let shared = SystemCoordinator()

    private weak var router: AppRouter?
    private var store: TimelineStore?
    private var cancellables: Set<AnyCancellable> = []
    private var eventsTask: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid

    /// Taps that arrived before the router was bound (a cold launch from a notification).
    private var pendingResponses: [(action: String, info: [String: String])] = []

    // The Live Activity follows the recording.
    private var activityStarted = false
    private var activityPaused = false

    /// Set once at launch, before the app finishes launching, so a cold launch from a notification
    /// action is delivered to us.
    func installNotificationDelegate() {
        UNUserNotificationCenter.current().delegate = self
        SystemNotifications.registerCategories()
    }

    // MARK: Binding

    func bind(router: AppRouter, store: TimelineStore) {
        guard self.router == nil else { return }
        self.router = router
        self.store = store
        observeRecording()
        eventsTask = Task { [weak self] in
            for await event in CoreEvents.shared.stream() {
                guard let self else { return }
                await self.handle(event)
            }
        }
        // Whatever was asked while the app was not running (a Shortcut, the Record control).
        for kind in SkjaldSystemAction.drain() { perform(kind) }
        let waiting = pendingResponses
        pendingResponses = []
        for item in waiting { respond(action: item.action, info: item.info) }
        scheduleReminderRefresh()
    }

    // MARK: System actions

    /// Posted by the intents (`SkjaldSystemAction.request`): act on everything waiting.
    func systemActionRequested() {
        for kind in SkjaldSystemAction.drain() { perform(kind) }
    }

    func perform(_ kind: String) {
        guard let router else { return }
        switch kind {
        case SkjaldSystemAction.start:
            // The record flow asks to announce first when that is on; a take already running is shown.
            if !router.path.contains(.recording) { router.push(.recording) }
        case SkjaldSystemAction.stop:
            stopRecording()
        case SkjaldSystemAction.sendLast:
            if let id = latestSessionId() { router.presentedSheet = .share(sessionId: id) }
        case SkjaldSystemAction.ask:
            // Across every kept session; one already on screen is left alone.
            if router.path.last != .ask(sessionId: nil) { router.push(.ask(sessionId: nil)) }
        default:
            break
        }
    }

    private func latestSessionId() -> String? {
        store?.sessions.max { $0.startedAt < $1.startedAt }?.id
    }

    /// Stop from the Lock Screen or Siri: ends the take like Done does, then lands on Processing when
    /// the recording screen is not there to do it.
    private func stopRecording() {
        let model = RecordingModel.shared
        guard model.phase == .live else { return }
        holdBackgroundTime()
        Task { [weak self] in
            await model.done()
            guard let self, let router = self.router else { return }
            if let finished = model.finished, !router.path.contains(.recording) {
                model.acknowledgeFinished()
                if let id = finished.meetingId { router.path.append(.processing(id: id)) }
            }
        }
    }

    /// The write-up runs in the core after Stop; with the app behind the lock screen, keep it alive
    /// until the outcome event (or 25 seconds), so the "written up" notification can fire.
    private func holdBackgroundTime() {
        guard UIApplication.shared.applicationState != .active, backgroundTask == .invalid else { return }
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "skjald.outcome") { [weak self] in
            Task { @MainActor in self?.endBackgroundTime() }
        }
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 25_000_000_000)
            self?.endBackgroundTime()
        }
    }

    private func endBackgroundTime() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    // MARK: Notification taps

    /// A tap on a notification or one of its buttons. `info` is the notification's userInfo.
    func respond(action: String, info: [String: String]) {
        guard let router else {
            pendingResponses.append((action, info))
            return
        }
        // Outcome ready: the Outcome tab of that session.
        if info["kind"] == SystemNotifications.outcomeKind || info["kind"] == SystemNotifications.importKind, let id = info["meetingId"] {
            router.path = [.session(id: id)]
            return
        }
        if info["kind"] == "recording_paused" {
            if !router.path.contains(.recording), RecordingModel.shared.phase != .idle { router.push(.recording) }
            return
        }
        // A meeting reminder: Record starts the take for that meeting. A plain tap only opens the app.
        guard action == SystemReminderPlanner.actionRecord, let target = SystemReminderExtra.parse(info) else { return }
        // While the room check is showing the target is set too: Start takes it.
        guard RecordingModel.shared.phase == .idle || RecordingModel.shared.phase == .checking else {
            if !router.path.contains(.recording) { router.push(.recording) }
            return
        }
        NextRecordingTarget.shared.set(RecordingTarget(
            title: target.title, eventId: target.eventId, source: target.source, start: target.start.isEmpty ? nil : target.start,
            attendees: target.attendees, meetingLink: target.meetingLink))
        if !router.path.contains(.recording) { router.push(.recording) }
    }

    // MARK: Core events

    private func handle(_ event: CoreEvent) async {
        struct Written: Decodable { let meetingId: String }
        struct Imported: Decodable { let meetingId: String; let title: String }
        guard let core = try? await store?.sharedCore() else { return }
        switch event.name {
        case "outcome-written":
            endBackgroundTime()
            if let written = event.decode(Written.self) {
                await SystemNotifications.postOutcomeReady(core: core, meetingId: written.meetingId)
            }
        case "outcome-failed":
            endBackgroundTime()
        case "import-complete":
            if let done = event.decode(Imported.self) {
                await SystemNotifications.postImportFinished(core: core, meetingId: done.meetingId, title: done.title)
            }
        default:
            break
        }
    }

    // MARK: Reminders

    /// Refreshes the scheduled reminders soon; calls close together become one.
    func scheduleReminderRefresh(after delay: TimeInterval = 0.4) {
        refreshTask?.cancel()
        refreshTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
            guard !Task.isCancelled, let self, let store = self.store, let core = try? await store.sharedCore() else { return }
            await SystemNotifications.refreshReminders(core: core)
        }
    }

    private var lastPathCount = 0

    func pathChanged(count: Int) {
        if count < lastPathCount { scheduleReminderRefresh() }
        lastPathCount = count
    }

    // MARK: The Live Activity and the paused notification follow the recording

    private func observeRecording() {
        let model = RecordingModel.shared
        model.$phase.combineLatest(model.$state, model.$interruptedAt)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.syncRecording() }
            .store(in: &cancellables)
    }

    private var interruptedNotified = false

    private func syncRecording() {
        let model = RecordingModel.shared
        switch model.phase {
        case .live:
            let paused = model.isPaused
            let elapsed = model.seconds(at: Date())
            if !activityStarted {
                // The first poll carries the title; wait for it.
                guard let state = model.state else { return }
                SystemLiveActivity.shared.start(title: state.title ?? "", timerStart: Date().addingTimeInterval(-elapsed))
                activityStarted = true
                activityPaused = paused
            } else if paused != activityPaused {
                SystemLiveActivity.shared.update(paused: paused, elapsed: elapsed)
                activityPaused = paused
            }
            if model.interruptedAt != nil, !interruptedNotified {
                interruptedNotified = true
                if let store { Task { if let core = try? await store.sharedCore() { await SystemNotifications.postPausedByCall(core: core) } } }
            } else if model.interruptedAt == nil, interruptedNotified {
                interruptedNotified = false
                SystemNotifications.clearPausedByCall()
            }
        case .saving, .idle, .starting, .checking:
            if activityStarted {
                SystemLiveActivity.shared.end()
                activityStarted = false
            }
            if interruptedNotified {
                interruptedNotified = false
                SystemNotifications.clearPausedByCall()
            }
        }
    }
}

// MARK: - UNUserNotificationCenterDelegate

extension SystemCoordinator: UNUserNotificationCenterDelegate {
    /// A reminder is worth a banner even with the app open (the person may be in another meeting's
    /// notes); the outcome and import ones are only posted while the app is behind.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list, .sound])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        var info: [String: String] = [:]
        for (key, value) in response.notification.request.content.userInfo {
            if let key = key as? String, let value = value as? String { info[key] = value }
        }
        let action = response.actionIdentifier
        Task { @MainActor in SystemCoordinator.shared.respond(action: action, info: info) }
        completionHandler()
    }
}

// MARK: - The app-root modifier

extension View {
    /// Live Activity, Shortcuts, reminders and notification taps (Features/System). Apply once, inside
    /// the environment that carries `TimelineStore` and `AppRouter`.
    func systemIntegration() -> some View { modifier(SystemIntegrationModifier()) }
}

private struct SystemIntegrationModifier: ViewModifier {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content
            .task { SystemCoordinator.shared.bind(router: router, store: store) }
            .onChange(of: scenePhase) { phase in
                // The on-device models run on the GPU, which iOS refuses an app that is not in front.
                // The core holds that work (live speech, the write-up) until this says it is back.
                cloudSetAppForeground(foreground: phase != .background)
                if phase == .active {
                    SystemCoordinator.shared.systemActionRequested()
                    SystemCoordinator.shared.scheduleReminderRefresh()
                } else if phase == .background {
                    SystemBackgroundRefresh.schedule()
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: SkjaldSystemAction.notification)) { _ in
                SystemCoordinator.shared.systemActionRequested()
            }
            .onReceive(NotificationCenter.default.publisher(for: .skjaldRemindersChanged)) { _ in
                SystemCoordinator.shared.scheduleReminderRefresh()
            }
            // Leaving Settings (where the lead time and the calendars are chosen) refreshes the reminders too.
            .onChange(of: router.path) { path in SystemCoordinator.shared.pathChanged(count: path.count) }
    }
}
