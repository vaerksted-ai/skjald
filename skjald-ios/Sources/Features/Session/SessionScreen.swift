import SwiftUI
import UIKit

/// The iPhone Session (IosSessionScreen.tsx, design handoff v5): over a scroll-edge fade, a glass
/// back button, the segmented control (Outcome, Transcript, Notes) and Send; the tab's pane under it;
/// and at the foot only the Ask bar, which answers in a glass card over the session (`AskBar`).
///
/// Send presents `Sheet.share` (the share workstream's). The old "..." menu now sits on the Outcome tab.
struct SessionScreen: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss
    @Environment(\.deskLayout) private var deskLayout
    @Environment(\.scenePhase) private var scenePhase

    let sessionId: String
    @StateObject private var model: SessionModel

    init(sessionId: String) {
        self.sessionId = sessionId
        _model = StateObject(wrappedValue: SessionModel(sessionId: sessionId))
    }

    var body: some View {
        ZStack {
            Theme.background.ignoresSafeArea()

            if model.covered {
                lockedCover
            } else if let session = model.session {
                content(session)
            } else {
                Text(model.error ?? "")
                    .font(Theme.body(15))
                    .foregroundStyle(Theme.muted)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 32)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            if let toast = model.toast {
                VStack {
                    SessionToastView(toast: toast)
                        .padding(.top, 8)
                        .transition(.move(edge: .top).combined(with: .opacity))
                    Spacer()
                }
                .zIndex(3)
            }
        }
        .animation(.easeOut(duration: 0.2), value: model.toast)
        .toolbar(.hidden, for: .navigationBar)
        .navigationBarBackButtonHidden(true)
        .background(SessionSwipeBack())
        .sessionDebugState(model)
        .task {
            model.coreProvider = { try await store.coreHandle() }
            model.refreshHome = { await store.load() }
            await model.start()
            await model.unlock()
        }
        .onChange(of: scenePhase) { phase in
            if phase == .background { model.lock() }
            if phase == .active { Task { await model.unlockIfWaiting() } }
        }
        .onDisappear { model.audio.pause() }
        .onReceive(NotificationCenter.default.publisher(for: .deskTagSession)) { _ in model.tagOpen = true }
        // Cmd+E (export) opens Send; Cmd+Return sends to the default destination; Space plays or pauses.
        .onReceive(NotificationCenter.default.publisher(for: .deskExportSession)) { _ in deskOpenSend(to: nil) }
        .onReceive(NotificationCenter.default.publisher(for: .deskSendDefault)) { _ in deskOpenSend(to: model.session?.sendTarget?.id) }
        .onReceive(NotificationCenter.default.publisher(for: .deskPlayPause)) { _ in
            guard model.audio.available, model.tab == .transcript || model.audio.playing else { return }
            model.audio.toggle()
        }
        .onChange(of: router.presentedSheet) { sheet in
            // Closing Send: a send may have gone out, so the status here and in the list is read again.
            if sheet == nil { Task { await model.load(); await store.load() } }
        }
        .deskDialog(item: $model.editing, height: 600) { target in
            if let session = model.session {
                EditLineSheet(
                    model: model, target: target, speakers: session.speakers,
                    onHear: { if let t = target.t { model.audio.playFrom(t) } },
                    onCancel: { model.editing = nil },
                    onSave: { result in Task { await model.saveEdit(target, result: result) } }
                )
            }
        }
        .deskDialog(isPresented: Binding(get: { model.renamingVoice != nil }, set: { if !$0 { model.closeVoiceSheet() } }), height: 640) {
            if let voice = model.renamingVoice {
                VoiceSheet(model: model, audio: model.audio, voice: voice).id(voice.id)
            }
        }
        .deskDialog(isPresented: Binding(get: { model.link.sheetOpen }, set: { if !$0 { model.link.closeSheet() } }), height: 600) {
            CalendarLinkSheet(link: model.link)
        }
        .deskDialog(isPresented: $model.tagOpen, height: 420) {
            if let session = model.session {
                TagPickerSheet(
                    sessionTitle: session.title, currentTag: session.tag, tags: model.tags, rules: model.rules,
                    onPick: { tag in Task { await model.pickTag(tag) } }
                )
            }
        }
        .deskDialog(isPresented: $model.reprocessOpen, height: 420) {
            ReprocessSheet(
                initialLanguage: SessionLanguages.startingLanguage(heard: model.session?.languages ?? []),
                heard: model.session?.languages ?? [],
                onCancel: { model.reprocessOpen = false },
                onStart: { language in Task { await model.startReprocess(language: language) } }
            )
        }
        .alert("Delete this meeting", isPresented: $model.deleteAsked) {
            Button("Delete", role: .destructive) {
                Task {
                    if await model.deleteMeeting() {
                        router.popToRoot()
                        dismiss()
                    }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Delete \u{201C}\(model.session?.title ?? "this meeting")\u{201D}? The recording, the transcript and the write-up are removed from this device.")
        }
    }

    private func deskOpenSend(to destination: String?) {
        model.audio.pause()
        DeskSendRequest.shared.sendTo = destination
        router.presentedSheet = .share(sessionId: sessionId)
    }

    // MARK: Locked

    /// What a sensitive meeting shows until Face ID or the passcode says yes: no title, no text.
    private var lockedCover: some View {
        VStack(spacing: 16) {
            Image(systemName: "lock.fill")
                .font(.system(size: 28, weight: .medium))
                .foregroundStyle(Theme.cyan)
                .accessibilityHidden(true)
            Text("Sensitive meeting")
                .font(Theme.body(20, weight: .bold))
                .foregroundStyle(Theme.foreground)
            Button { Task { await model.unlock() } } label: {
                Text("Unlock")
                    .font(Theme.body(15, weight: .semibold))
                    .foregroundStyle(Theme.cyan)
                    .padding(.horizontal, 24)
                    .frame(minHeight: 44)
                    .sessionGlass(Capsule())
            }
            .sessionPress()
            .accessibilityLabel("Unlock with Face ID or passcode")
            Button { dismiss() } label: {
                Text("Back")
                    .font(Theme.body(15))
                    .foregroundStyle(Theme.dim)
                    .frame(minHeight: 44)
            }
            .accessibilityLabel("Back")
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Content

    private func content(_ session: SessionView) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    pane(session)
                        .id(model.tab)
                }
                .padding(.horizontal, 28)
                .padding(.top, 4)
                // Room for the Ask bar floating over the foot.
                .padding(.bottom, 110)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .top, spacing: 0) { header(session) }
            .overlay(alignment: .bottom) { askBar }
            .animation(.easeOut(duration: 0.2), value: model.tab)
            // A search result or an Ask citation opens here: bring its line into view.
            .onChange(of: model.focusLine) { id in
                guard let id else { return }
                withAnimation { proxy.scrollTo(id, anchor: .center) }
            }
        }
    }

    @ViewBuilder
    private func pane(_ session: SessionView) -> some View {
        switch model.tab {
        case .transcript: TranscriptTab(model: model, audio: model.audio, session: session)
        case .notes: NotesTab(model: model, session: session)
        case .outcome: OutcomeTab(model: model, session: session)
        }
    }

    // MARK: Header

    private func header(_ session: SessionView) -> some View {
        let ticked = session.outcome.actions.filter(\.done).count
        let tabLabel: (SessionTab) -> String = { tab in
            tab == .outcome ? VoiceNaming.outcomeTabLabel(ticked: ticked, total: session.outcome.actions.count) : tab.label
        }
        return HStack(spacing: 8) {
            if !deskLayout {
                Button { dismiss() } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Theme.cyan)
                        .frame(width: 40, height: 40)
                        .sessionGlass(Circle())
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .sessionPress()
                .padding(.horizontal, -2)
                .accessibilityLabel("Back")
            }

            SessionGlassTabs(items: SessionTab.allCases, value: model.tab, label: tabLabel) { model.changeTab($0) }

            sendButton
        }
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .padding(.bottom, 20)
        .denseTypeSize()
        .background(
            LinearGradient(stops: [.init(color: SessionStyle.edgeOpaque, location: 0.4), .init(color: SessionStyle.edgeClear, location: 1)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea(edges: .top)
        )
    }

    /// Send, 40 pt at the top right. White with a dark icon while the Send sheet is open.
    private var sendButton: some View {
        let open = router.presentedSheet == .share(sessionId: sessionId)
        return Button {
            model.audio.pause()
            router.presentedSheet = .share(sessionId: sessionId)
        } label: {
            Image(systemName: "square.and.arrow.up")
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(open ? Theme.background : Theme.cyan)
                .frame(width: 40, height: 40)
                .background {
                    if open { Circle().fill(Color(hex: 0xF3EEF6)) } else { Color.clear.sessionGlass(Circle()) }
                }
                .frame(width: 44, height: 44)
                .contentShape(Circle())
        }
        .sessionPress()
        .animation(.easeOut(duration: 0.2), value: open)
        .accessibilityLabel("Send")
    }

    // MARK: Ask

    /// The foot: only the Ask bar. Typing in it makes the answer rise above it; a cited moment opens the
    /// Transcript tab at that line.
    private var askBar: some View {
        AskBar(meetingId: sessionId) { citation in
            model.audio.pause()
            guard citation.meetingId == sessionId else { router.push(.session(id: citation.meetingId)); return }
            model.changeTab(.transcript)
            DispatchQueue.main.async { model.focusLine = citation.lineId }
        }
        .denseTypeSize()
    }
}

// MARK: - Glass tabs

/// The session's glass segmented control (SessionGlassTabs.tsx): a pill with a 3 pt inset; each segment is
/// 34 pt high, 13 semibold, and the selected one is `seg-on`. It fills the space between the header's
/// buttons.
private struct SessionGlassTabs: View {
    let items: [SessionTab]
    let value: SessionTab
    let label: (SessionTab) -> String
    let onChange: (SessionTab) -> Void
    @Namespace private var selection

    var body: some View {
        HStack(spacing: 2) {
            ForEach(items, id: \.self) { item in
                Button {
                    guard item != value else { return }
                    UISelectionFeedbackGenerator().selectionChanged()
                    onChange(item)
                } label: {
                    Text(label(item))
                        .font(Theme.body(13, weight: .semibold))
                        .foregroundStyle(item == value ? Theme.foreground : Theme.muted)
                        .lineLimit(1).minimumScaleFactor(0.8)
                        .frame(maxWidth: .infinity)
                        .frame(minHeight: 34)
                        .background {
                            if item == value {
                                Capsule().fill(SessionStyle.segOn).matchedGeometryEffect(id: "seg", in: selection)
                            }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(item == value ? .isSelected : [])
            }
        }
        .padding(3)
        // A segmented control shares the header's width with two buttons: it stops growing at xxxLarge.
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .sessionGlass(Capsule())
        .animation(.easeOut(duration: 0.2), value: value)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Session")
    }
}

// MARK: - Toast

/// The web app's sonner toast: a glass pill with the message and its detail.
private struct SessionToastView: View {
    let toast: SessionToast

    var body: some View {
        HStack(spacing: 10) {
            if toast.isLoading { ProgressView().tint(Theme.foreground) }
            VStack(alignment: .leading, spacing: 2) {
                Text(toast.title).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                if let detail = toast.detail {
                    Text(detail).font(Theme.body(13)).foregroundStyle(Theme.muted)
                }
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .frame(maxWidth: 340, alignment: .leading)
        .sessionGlassSheet(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 16)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Swipe back

/// The header replaces the navigation bar, which would also take the interactive swipe-back with it.
/// This gives the gesture back.
private struct SessionSwipeBack: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> Resolver { Resolver() }
    func updateUIViewController(_ controller: Resolver, context: Context) {}

    final class Resolver: UIViewController {
        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let nav = navigationController, nav.viewControllers.count > 1,
                  let gesture = nav.interactivePopGestureRecognizer else { return }
            gesture.delegate = nil
            gesture.isEnabled = true
        }
    }
}
