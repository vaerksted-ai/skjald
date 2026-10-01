import SwiftUI

@main
struct SkjaldApp: App {
    @StateObject private var store = TimelineStore()
    @StateObject private var router = AppRouter()

    var body: some Scene {
        WindowGroup {
            HomeScreen()
                .environmentObject(store)
                .environmentObject(router)
                .task { await store.load() }
                .shareToastHost()
        }
    }
}
