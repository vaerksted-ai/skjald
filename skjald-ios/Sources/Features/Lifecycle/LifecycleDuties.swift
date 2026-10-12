import SwiftUI

/// The launch and background duties the Tauri app does in `setup()` and on a timer (Rust:
/// `skjald-core/src/lifecycle.rs`): the retention schedule, resuming webhook deliveries, failing a
/// summary a crash left pending, clearing stale transient files, and applying iOS Data Protection.
///
/// `TimelineStore` calls `coreOpened` once, right after it opens the core (the "cold" duties). The
/// foreground and the once-a-day timer run the retention schedule again, which the core throttles itself.
/// "Delete audio after the outcome" needs nothing here: the core runs it when an outcome is written.
@MainActor
final class LifecycleDuties {
    static let shared = LifecycleDuties()

    /// What the last Data Protection pass read back (`nil` until it ran, or when the folder is missing).
    /// The processing record asks again when it is built, so this is for diagnostics.
    private(set) var dataProtectionVerified: Bool?
    private(set) var lastReport: LaunchDutiesReport?
    private var dailyTask: Task<Void, Never>?
    private var started = false

    /// The core was just opened: run the cold duties, adopt the core's theme, start the daily timer.
    func coreOpened(_ core: SkjaldCore, dataRoot: URL) {
        guard !started else { return }
        started = true
        // The core is the one source of the theme; the app only caches it for first paint.
        ThemeSettings.shared.adopt(core.themePreference())
        SettingsTheme.apply(core.themePreference())
        Task { await run(.cold, core: core) }
        applyDataProtection(root: dataRoot)
        dailyTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: Self.dailySeconds * 1_000_000_000)
                await self?.run(.daily, core: core)
            }
        }
    }

    /// The app is back in front: the schedule again if it has not just run, and protect any new files.
    func becameActive(core: SkjaldCore, dataRoot: URL) {
        guard started else { return }
        Task { await run(.foreground, core: core) }
        applyDataProtection(root: dataRoot)
    }

    static let dailySeconds: UInt64 = 24 * 60 * 60

    private func run(_ moment: LaunchMoment, core: SkjaldCore) async {
        let report = await core.runLaunchDuties(moment: moment)
        lastReport = report
        // A delete or a failed attempt changes what Home shows.
        if report.recordingsDeleted > 0 || report.sessionsDeleted > 0 || report.interruptedAttempts > 0 || report.staleDiarization > 0 {
            NotificationCenter.default.post(name: .skjaldLifecycleChangedData, object: nil)
        }
    }

    /// Off the main thread: it walks the whole app folder. Never fails the app; a folder that is not
    /// there yet is simply not verified.
    private func applyDataProtection(root: URL) {
        Task.detached(priority: .utility) {
            let verified = DataProtection.protect(root: root)
            await MainActor.run { LifecycleDuties.shared.dataProtectionVerified = verified }
        }
    }
}

extension Notification.Name {
    /// The duties removed or failed something Home may be showing; Home reloads.
    static let skjaldLifecycleChangedData = Notification.Name("skjald.lifecycle.changed-data")
}

private struct LifecycleDutiesModifier: ViewModifier {
    @EnvironmentObject private var store: TimelineStore
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content
            .onChange(of: scenePhase) { phase in
                guard phase == .active else { return }
                Task {
                    guard let core = try? await store.coreHandle() else { return }
                    LifecycleDuties.shared.becameActive(core: core, dataRoot: store.databaseURL.deletingLastPathComponent())
                    SyncModel.shared.becameActive()
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: .skjaldLifecycleChangedData)) { _ in
                Task { await store.load() }
            }
    }
}

extension View {
    /// Foreground trigger for the lifecycle duties and the reload after they changed data. Apply once at
    /// the app root, inside the environment that carries `TimelineStore`.
    func lifecycleDuties() -> some View { modifier(LifecycleDutiesModifier()) }
}
