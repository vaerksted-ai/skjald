import SwiftUI

/// Debug-only launch options, so any screen can be reached (and screenshotted in the Simulator) without
/// tapping through the app. Release builds contain none of this.
///
///     xcrun simctl launch <device> skjald.vaerksted.ai -skjaldSeed -skjaldRoute session:demo-1
///
/// - `-skjaldSeed`            load the sample sessions (the same ones as the wordmark long-press menu)
/// - `-skjaldRoute <route>`   push a screen after launch:
///       session:<id> | processing:<id> | recording | settings | settings:<page> | import | ask | ask:<id>
///       sheet:share:<id> | sheet:import | sheet:onboarding | sheet:consent | sheet:paywall | sheet:sync (needs SettingsFlags.sync)
/// - `-skjaldWatchPaired`    pretend a watch is paired (Settings > Apple Watch shows); route `watchcard` opens its participant card
/// - `-skjaldCalendarSample`  show a Google and an Outlook account as connected, with sample events on Home
/// - `-skjaldDelay <seconds>` wait before routing (default 1.0), for slower first loads
extension View {
    func debugLaunch() -> some View {
        #if DEBUG
        modifier(DebugLaunchModifier())
        #else
        self
        #endif
    }
}

#if DEBUG
private struct DebugLaunchModifier: ViewModifier {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter

    func body(content: Content) -> some View {
        content.task { await run() }
    }

    private func value(after flag: String) -> String? {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: flag), args.indices.contains(i + 1) else { return nil }
        return args[i + 1]
    }

    private func run() async {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-skjaldSeed") { await store.loadSampleSessions() }
        // A take cut short, for the recovery card (recording-completeness stream).
        if RecoveryDebug.requested { RecoveryDebug.plant(appDataDir: store.databaseURL.deletingLastPathComponent()) }
        if CalendarDebugSample.requested, (try? await store.sharedCore()) != nil {
            try? CalendarDebugSample.seedConnections(databaseAt: store.databaseURL)
            CoreEvents.shared.onEvent(name: "calendar-changed", payloadJson: "{}")
        }
        let delay = Double(value(after: "-skjaldDelay") ?? "") ?? 1.0
        if args.contains("-skjaldWatchPaired") {
            try? await Task.sleep(nanoseconds: UInt64((delay + 0.5) * 1_000_000_000))
            await MainActor.run {
                WatchState.shared.status = WatchRules.Status(
                    supported: true, paired: true, installed: true, reachable: true, queueCount: 2, queueBytes: 3_200_000)
            }
        }
        guard let route = value(after: "-skjaldRoute") else { return }
        try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
        await MainActor.run { open(route) }
    }

    @MainActor private func open(_ route: String) {
        let parts = route.split(separator: ":", maxSplits: 2).map(String.init)
        switch parts.first ?? "" {
        case "session": if parts.count > 1 { router.push(.session(id: parts[1])) }
        case "tag":
            // A session with its tag picker open (the iPad dialog / iPhone sheet).
            guard parts.count > 1 else { return }
            router.push(.session(id: parts[1]))
            Task { try? await Task.sleep(nanoseconds: 1_500_000_000); NotificationCenter.default.post(name: .deskTagSession, object: nil) }
        case "processing": if parts.count > 1 { router.push(.processing(id: parts[1])) }
        case "recording":
            if parts.count > 1 { RecordingModel.shared.debugPresent(parts[1]) }
            router.push(.recording)
        case "settings": router.push(parts.count > 1 ? .settingsPage(parts[1]) : .settings)
        case "import": router.push(.importAudio)
        case "watchcard": WatchState.shared.openCard("debug")
        case "ask": router.push(.ask(sessionId: parts.count > 1 ? parts[1] : nil))
        case "sheet":
            guard parts.count > 1 else { return }
            switch parts[1] {
            case "share": if parts.count > 2 { router.presentedSheet = .share(sessionId: parts[2]) }
            case "import": router.presentedSheet = .importAudio
            case "onboarding":
                OnboardingGate.shared.isPresentingFullScreen = true
                if parts.count > 2 {
                    let state = parts[2]
                    Task { try? await Task.sleep(nanoseconds: 1_500_000_000); await OnboardingGate.shared.model.debugPreview(state) }
                }
            case "consent": router.presentedSheet = .consent
            case "paywall": router.presentedSheet = .paywall
            case "sync": if SettingsFlags.sync { router.presentedSheet = .syncSetup }
            default: break
            }
        default: break
        }
    }
}
#endif
