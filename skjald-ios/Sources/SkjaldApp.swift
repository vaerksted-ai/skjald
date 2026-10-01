import SwiftUI

@main
struct SkjaldApp: App {
    @StateObject private var store = TimelineStore()

    var body: some Scene {
        WindowGroup {
            TimelineView()
                .environmentObject(store)
                .task { await store.load() }
        }
    }
}
