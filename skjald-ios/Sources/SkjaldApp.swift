import SwiftUI

@main
struct SkjaldApp: App {
    @UIApplicationDelegateAdaptor(SkjaldAppDelegate.self) private var appDelegate
    @StateObject private var store: TimelineStore
    @StateObject private var router = AppRouter()

    init() {
        // Where the phone is, before anything can read "Where you record". An app has no LANG, so without this a
        // German phone starts as Denmark and records with no consent hold. A country chosen in Settings still wins.
        consentSetHostRegion(tag: Locale.current.region?.identifier ?? "")
        let store = TimelineStore()
        _store = StateObject(wrappedValue: store)
        // The watch's recordings arrive through WatchConnectivity, which wakes the app in the background
        // with no window. The receiver must exist by the end of launch, not when the first view appears
        // (`.watchHost()`), or a recording sent while the app is closed waits until someone opens it.
        WatchConnection.shared.start { try await store.coreHandle() }
        // Schibsted Grotesk, Source Serif 4 and JetBrains Mono, before the first view draws.
        FontRegistry.ensure()
        // Before the app finishes launching, so a cold launch from a notification button reaches us.
        SystemCoordinator.shared.installNotificationDelegate()
        SystemBackgroundRefresh.register()
        // The background upload to Skjald Cloud and the poll for a finished job.
        CloudUploadWiring.install()
        // Sync's background pass (T-28). Registers nothing while `SettingsFlags.sync` is off.
        SyncBackground.register { try await store.coreHandle() }
        // Model downloads by the system's background transfer service: they go on with the phone locked.
        ModelDownloadWiring.install()
        // The memory trail in the diagnostics log (a kill for passing the limit otherwise leaves nothing).
        MemoryWatch.start()
        // The APNs token for "Your meeting is ready" pushes, given to the core at sign-in.
        PushRegistration.install()
        // StoreKit's transaction updates, from launch, so a purchase finished outside the app is not missed.
        Task { @MainActor in PlanModel.shared.start { try await store.coreHandle() } }
    }

    var body: some Scene {
        WindowGroup {
            AppShell()
                .debugLaunch()
                .opensSentFiles()
                .watchHost()
                .pushTokenHost()
                .systemIntegration()
                .lifecycleDuties()
                .environmentObject(store)
                .environmentObject(router)
                .shareToastHost()
        }
    }
}
