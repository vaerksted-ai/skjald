import SwiftUI

/// The iPad shell (components/desk/DeskShell.tsx): the Home list in a 340 pt sidebar, the session,
/// recording or settings as the detail pane. Home is the very same `HomeScreen`, told through
/// `deskLayout` not to own a navigation stack; its pushes go to `router.path` as on the phone and
/// this shell turns that path into the detail: opening something replaces what the pane shows.
struct DeskShell: View {
    @EnvironmentObject private var router: AppRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Whether the sidebar is in front while the window is too narrow for both (see `DeskLayoutRules`).
    @State private var sidebarOpen = true

    var body: some View {
        GeometryReader { geo in
            let compact = DeskLayoutRules.isCompact(width: geo.size.width)
            let sidebarVisible = !compact || sidebarOpen
            ZStack(alignment: .leading) {
                Theme.background.ignoresSafeArea()
                AmbientGlow()
                // One HomeScreen in both shapes, so its state survives a rotation: beside the pane when there is room, over it
                // (or off to the side) when there is not.
                VStack(spacing: 0) {
                    if compact && !sidebarOpen { sidebarButton }
                    DeskDetail()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        // Send, Import and the tag/correct/rename dialogs draw over the pane, not the sidebar.
                        .modifier(DeskRouterSheets())
                }
                .padding(.leading, compact ? 0 : DeskLayoutRules.sidebarWidth)
                if compact && sidebarOpen && !router.path.isEmpty {
                    Theme.scrim.ignoresSafeArea()
                        .onTapGesture { setSidebar(false) }
                        .accessibilityLabel("Close meetings").accessibilityAddTraits(.isButton)
                }
                HomeScreen()
                    .frame(width: DeskLayoutRules.sidebarWidth)
                    .background(compact ? Theme.background : Color.clear)
                    .offset(x: sidebarVisible ? 0 : -DeskLayoutRules.sidebarWidth)
                    .allowsHitTesting(sidebarVisible)
                    .accessibilityHidden(!sidebarVisible)
            }
            .onChange(of: compact) { isCompact in sidebarOpen = !isCompact || router.path.isEmpty }
            .onChange(of: router.path) { path in
                collapse(path)
                // A narrow window shows one thing: a meeting picked from the list takes the whole width.
                if compact { setSidebar(path.isEmpty) }
            }
        }
        .environment(\.deskLayout, true)
        .environment(\.deskPresentation, .dialog)
    }

    private func setSidebar(_ open: Bool) {
        if reduceMotion { sidebarOpen = open } else { withAnimation(.easeOut(duration: 0.22)) { sidebarOpen = open } }
    }

    /// Brings the list back over the pane when the window is too narrow to show both.
    private var sidebarButton: some View {
        HStack {
            Button { setSidebar(true) } label: {
                Image(systemName: "sidebar.left").font(.system(size: 17, weight: .semibold)).foregroundStyle(Theme.cyan)
                    .frame(width: 44, height: 44).glass()
            }
            .buttonStyle(PressStyle())
            .accessibilityLabel("Show meetings")
            Spacer()
        }
        .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 4)
    }

    /// One thing at a time in the pane. The exception is Ask, which sits over its session.
    private func collapse(_ path: [Route]) {
        guard let last = path.last else { return }
        var wanted = [last]
        if case .ask = last, path.count >= 2, case .session = path[path.count - 2] { wanted = [path[path.count - 2], last] }
        if path != wanted { router.path = wanted }
    }
}

/// When the iPad's window cannot hold the 340 pt sidebar and a readable pane.
enum DeskLayoutRules {
    static let sidebarWidth: CGFloat = 340
    /// Outcome and Transcript are cramped below this width.
    // TODO(product): 480 pt is the handoff's figure; an 11-inch iPad in portrait (834 pt) leaves 494 pt and keeps both.
    static let minimumPane: CGFloat = 480

    /// The pane that is left beside the sidebar is narrower than `minimumPane`: Slide Over, a narrow Split View, an iPad mini.
    static func isCompact(width: CGFloat) -> Bool { width - sidebarWidth < minimumPane }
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
