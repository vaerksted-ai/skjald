import SwiftUI

@main
struct SkjaldApp: App {
    @UIApplicationDelegateAdaptor(SkjaldAppDelegate.self) private var appDelegate
    @StateObject private var store = TimelineStore()
    @StateObject private var router = AppRouter()

    init() {
        // Schibsted Grotesk, Source Serif 4 and JetBrains Mono, before the first view draws.
        FontRegistry.ensure()
        // Before the app finishes launching, so a cold launch from a notification button reaches us.
        SystemCoordinator.shared.installNotificationDelegate()
        SystemBackgroundRefresh.register()
        // The background upload to Skjald Cloud and the poll for a finished job.
        CloudUploadWiring.install()
        // Model downloads by the system's background transfer service: they go on with the phone locked.
        ModelDownloadWiring.install()
        // The memory trail in the diagnostics log (a kill for passing the limit otherwise leaves nothing).
        MemoryWatch.start()
        // The APNs token for "Your meeting is ready" pushes, given to the core at sign-in.
        PushRegistration.install()
        // StoreKit's transaction updates, from launch, so a purchase finished outside the app is not missed.
        Task { @MainActor in PlanModel.shared.start() }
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
