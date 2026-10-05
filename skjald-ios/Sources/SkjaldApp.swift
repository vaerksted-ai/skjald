import SwiftUI

@main
struct SkjaldApp: App {
    @StateObject private var store = TimelineStore()
    @StateObject private var router = AppRouter()

    init() {
        // Schibsted Grotesk, Source Serif 4 and JetBrains Mono, before the first view draws.
        FontRegistry.ensure()
        // Before the app finishes launching, so a cold launch from a notification button reaches us.
        SystemCoordinator.shared.installNotificationDelegate()
        SystemBackgroundRefresh.register()
    }

    var body: some Scene {
        WindowGroup {
            AppShell()
                .debugLaunch()
                .opensSentFiles()
                .watchHost()
                .systemIntegration()
                .lifecycleDuties()
                .environmentObject(store)
                .environmentObject(router)
                .shareToastHost()
        }
    }
}
