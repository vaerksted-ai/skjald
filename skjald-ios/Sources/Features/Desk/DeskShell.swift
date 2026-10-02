import SwiftUI

/// The iPad shell (components/desk/DeskShell.tsx): the Home list in a 340 pt sidebar, the session,
/// recording or settings as the detail pane. Home is the very same `HomeScreen`, told through
/// `deskLayout` not to own a navigation stack; its pushes go to `router.path` as on the phone and
/// this shell turns that path into the detail: opening something replaces what the pane shows.
struct DeskShell: View {
    @EnvironmentObject private var router: AppRouter

    var body: some View {
        ZStack {
            Theme.background.ignoresSafeArea()
            AmbientGlow()
            HStack(spacing: 0) {
                HomeScreen()
                    .frame(width: 340)
                DeskDetail()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    // Send, Import and the tag/correct/rename dialogs draw over the pane, not the sidebar.
                    .modifier(DeskRouterSheets())
            }
        }
        .environment(\.deskLayout, true)
        .environment(\.deskPresentation, .dialog)
        .onChange(of: router.path) { path in collapse(path) }
    }

    /// One thing at a time in the pane. The exception is Ask, which sits over its session.
    private func collapse(_ path: [Route]) {
        guard let last = path.last else { return }
        var wanted = [last]
        if case .ask = last, path.count >= 2, case .session = path[path.count - 2] { wanted = [path[path.count - 2], last] }
        if path != wanted { router.path = wanted }
    }
}

/// The detail pane for the routes in `router.path`.
private struct DeskDetail: View {
    @EnvironmentObject private var router: AppRouter

    private var base: Route? {
        router.path.first { if case .ask = $0 { return false } else { return true } } ?? router.path.first
    }
    private var askRoute: Route? {
        guard router.path.count > 1, let last = router.path.last, case .ask = last else { return nil }
        return last
    }

    var body: some View {
        NavigationStack {
            ZStack {
                if let route = base {
                    pane(route).id(route)
                } else {
                    DeskEmptyPane()
                }
            }
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(isPresented: Binding(
                get: { askRoute != nil },
                set: { if !$0, askRoute != nil { router.path.removeLast() } })
            ) {
                if let askRoute { RouteDestination(route: askRoute) }
            }
        }
    }

    @ViewBuilder private func pane(_ route: Route) -> some View {
        switch route {
        case .settings: DeskSettingsPane(page: nil)
        case .settingsPage(let page): DeskSettingsPane(page: page)
        default: RouteDestination(route: route)
        }
    }
}

private struct DeskEmptyPane: View {
    var body: some View {
        VStack(spacing: 14) {
            Wordmark(size: 34).opacity(0.55)
            Text("Pick a meeting, or press Record.")
                .font(Theme.body(15)).foregroundStyle(Theme.dim)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
