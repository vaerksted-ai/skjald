import SwiftUI

/// Home (design handoff v5, "Home is one list"): the wordmark, search and the settings avatar over a
/// list that scrolls under a scroll-edge fade, with the floating Record pill. Today (upcoming
/// calendar events, today's sessions), Yesterday and Last week are open; months and Earlier start
/// folded. Owned by the home workstream. (components/ios/home/IosHomeTimeline.tsx + IosShell.tsx)
struct HomeScreen: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @StateObject private var model = HomeModel()
    /// Crash recovery card (recording-completeness stream).
    @StateObject private var recovery = RecoveryModel()
    /// Rows say "FROM MAC" for meetings that came from another device (nothing while sync is off).
    @ObservedObject private var sync = SyncModel.shared
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.deskLayout) private var deskLayout
    @State private var headerHeight: CGFloat = 150

    var body: some View {
        homeRoot
        .homeSheetHost()
        .background(deskShortcuts)
        .environmentObject(model)
        .task {
            model.coreProvider = { try await store.coreHandle() }
            model.onStop = { Task { await stopRecording() } }
            model.start { query, filters in try await store.searchMoments(query, filters: filters) }
            #if DEBUG
            try? await Task.sleep(nanoseconds: 1_200_000_000)
            model.applyDebugLaunchOptions()
            #endif
        }
        .task {
            // Crash recovery and compact audio (recording-completeness): a card for a take that never
            // reached Stop, then the WAVs of saved takes are encoded in the background.
            recovery.onOpen = { id, finished in
                if finished { SessionTabRequest.next = "outcome"; router.push(.session(id: id)) } else { router.push(.processing(id: id)) }
            }
            await recovery.refresh()
            if let core = try? await RecordingCore.shared.core() { await CompactionQueue.shared.sweep(core: core) }
        }
        .onReceive(NotificationCenter.default.publisher(for: .skjaldTakeRecoverable)) { _ in
            Task { await recovery.refresh() }
        }
        .onReceive(RecordingModel.shared.$finished) { finished in
            // A saved take is new to the list. Home sits behind the recording screen (and is the sidebar on
            // iPad), so the list is reloaded when the take is saved, not when Home reappears.
            guard finished?.meetingId != nil else { return }
            Task { await store.load() }
        }
        .onChange(of: scenePhase) { phase in
            guard phase == .active else { return }
            model.becameActive()
            Task { await recovery.refresh() }
            Task { await store.load() }
        }
    }

    /// iPhone: Home owns the navigation stack. iPad (`deskLayout`): Home is the sidebar and the shell
    /// shows what `router.path` holds as the detail pane (Features/Desk/DeskShell.swift).
    @ViewBuilder private var homeRoot: some View {
        if deskLayout {
            homeBody
        } else {
            NavigationStack(path: $router.path) {
                homeBody
                    .navigationDestination(for: Route.self) { RouteDestination(route: $0) }
            }
        }
    }

    private var homeBody: some View {
        GeometryReader { geo in
            content(top: geo.safeAreaInsets.top, bottom: geo.safeAreaInsets.bottom)
                .ignoresSafeArea(.container)
        }
        .background(Theme.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
    }

    @ViewBuilder private var deskShortcuts: some View {
        if deskLayout { DeskShortcuts() }
    }

    // MARK: Layout

    private func content(top: CGFloat, bottom: CGFloat) -> some View {
        ZStack(alignment: .top) {
            AmbientGlow()
            scroll
            // Home's header overlays the list (which scrolls underneath the fade); the list pads
            // itself by the header's live height.
            HomeHeader(sessionCount: store.sessions.count, topInset: top)
                .background(GeometryReader { proxy in
                    Color.clear.preference(key: HeaderHeightKey.self, value: proxy.size.height)
                })
                .zIndex(1)
            // While the search field is open the keyboard covers the dock (as on the web, where the
            // fixed bar sits under it); SwiftUI would float it up above the keyboard instead.
            if model.search == nil {
                VStack {
                    Spacer()
                    RecordDock(bottomInset: bottom, onRecord: { startRecording(target: nil) })
                }
                .ignoresSafeArea(.keyboard)
                .zIndex(1)
            }
        }
        .onPreferenceChange(HeaderHeightKey.self) { headerHeight = $0 }
    }

    /// Home's own scroll area: padded by the header's height and 170 pt at the bottom for the floating
    /// Record pill and its fade; px-7 (28).
    private var scroll: some View {
        ScrollView {
            VStack(spacing: 0) {
                if model.search == nil { RecoveryCard(model: recovery) }
                body(for: model.search)
            }
                .padding(.horizontal, 28)
                .padding(.top, headerHeight)
                .padding(.bottom, 170)
        }
        .scrollDismissesKeyboardCompat()
        .refreshable { await store.load(); model.refreshCalendar() }
    }

    @ViewBuilder private func body(for search: String?) -> some View {
        if let message = store.errorMessage, store.sessions.isEmpty {
            MessageView(title: "Couldn't open Skjald", detail: message)
        } else if search != nil {
            // Typing in Home's search field replaces the list with matching moments; an empty open
            // field shows the idle line, as drawn.
            HomeSearchResults(sessions: store.sessions, onOpen: openResult, onAskAll: askAll)
        } else if store.loaded && store.sessions.isEmpty {
            #if DEBUG
            EmptyHome(download: model.download, onOpenDownload: openModels, onLoadSamples: { Task { await store.loadSampleSessions() } })
            #else
            EmptyHome(download: model.download, onOpenDownload: openModels)
            #endif
        } else {
            VStack(spacing: 0) {
                if let download = model.download {
                    DownloadCard(download: download, onOpen: openModels).padding(.top, 16)
                }
                HomeList(items: model.items(for: store.sessions), onOpen: openSession, onRecordEvent: recordEvent)
            }
        }
    }

    // MARK: Actions

    /// A take waiting for Skjald Cloud opens what says why (and, with no plan, the plan sheet); the rest open the session.
    private func openSession(_ id: String) {
        if let reason = model.cloudWaiting[id] {
            if CloudWaitCopy.opensPlanSheet(reason) { router.presentedSheet = .paywall } else { router.push(.processing(id: id)) }
            return
        }
        router.push(.session(id: id))
    }

    private func openResult(_ result: HomeSearchResult) {
        if let line = result.lineId {
            NextSessionFocus.shared.set(SessionFocus(sessionId: result.meetingId, tab: "transcript", lineId: line))
        }
        router.push(.session(id: result.meetingId))
    }

    /// "Ask all meetings about ...": the query waits in Ask's field for the person to send.
    private func askAll(_ query: String) {
        AskPrefill.shared.set(query)
        router.push(.ask(sessionId: nil))
    }

    /// "Where the download card leads": the model settings.
    private func openModels() { router.push(.settingsPage("models")) }

    /// The pink Record pill on a calendar event: its title, its calendar link and attendees.
    private func recordEvent(_ event: UpcomingEvent) {
        startRecording(target: RecordingTarget(
            title: event.title, eventId: event.id, source: event.source,
            start: ISO8601DateFormatter().string(from: event.start),
            attendees: event.attendees, meetingLink: event.meetingLink))
    }

    /// Stop from the dock or Cmd+R: the take is saved and Processing opens, as Done on the recording screen
    /// does (that screen handles it itself when it is the one showing).
    private func stopRecording() async {
        let recording = RecordingModel.shared
        await recording.done()
        guard router.path.last != .recording, let finished = recording.finished else { return }
        recording.acknowledgeFinished()
        if let id = finished.meetingId { router.push(.processing(id: id)) }
    }

    private func startRecording(target: RecordingTarget?) {
        NextRecordingTarget.shared.set(target)
        Haptics.tap()
        router.push(.recording)
    }
}

private struct HeaderHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 150
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = nextValue() }
}

private extension View {
    @ViewBuilder func scrollDismissesKeyboardCompat() -> some View {
        if #available(iOS 16.0, *) { self.scrollDismissesKeyboard(.interactively) } else { self }
    }
}

private struct MessageView: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(Theme.body(20, weight: .bold)).foregroundStyle(Theme.foreground)
            Text(detail).font(Theme.body(14)).foregroundStyle(Theme.dim)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 44)
    }
}
