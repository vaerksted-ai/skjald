import SwiftUI

@main
struct SkjaldApp: App {
    @StateObject private var store = TimelineStore()
    @StateObject private var router = AppRouter()

    init() {
        // Schibsted Grotesk, Source Serif 4 and JetBrains Mono, before the first view draws.
        FontRegistry.ensure()
    }

    var body: some Scene {
        WindowGroup {
            AppShell()
                .debugLaunch()
                .opensSentFiles()
                .watchHost()
                .environmentObject(store)
                .environmentObject(router)
                .shareToastHost()
        }
    }
}
