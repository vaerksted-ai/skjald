import SwiftUI
import UIKit

/// The iPhone Session (IosSessionScreen.tsx, design handoff v5): over a scroll-edge fade, a glass
/// back button, the segmented control (Outcome, Transcript, Notes) and the overflow menu; the
/// tab's pane under it; and at the foot Send beside the Ask field.
///
/// Ask and Send are other workstreams' screens: the Ask field pushes `Route.ask`, Send presents
/// `Sheet.share`.
struct SessionScreen: View {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss
    @Environment(\.deskLayout) private var deskLayout

    let sessionId: String
    @StateObject private var model: SessionModel

    init(sessionId: String) {
        self.sessionId = sessionId
        _model = StateObject(wrappedValue: SessionModel(sessionId: sessionId))
    }

    var body: some View {
        ZStack {
            Theme.background.ignoresSafeArea()

            if let session = model.session {
                content(session)
            } else {
                Text(model.error ?? "")
                    .font(Theme.body(15))
                    .foregroundStyle(Theme.muted)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 32)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            if let voice = model.renamingVoice, let session = model.session {
                RenameVoiceCard(
                    voice: voice,
                    guesses: SessionLogic.nameSuggestions(attendees: session.calendarEvent?.attendees, voices: model.voices, renamingId: voice.id),
                    others: model.voices.filter { $0.id != voice.id && $0.id != sessionMeSpeakerId },
                    saved: model.savedVoices,
                    onClose: { withAnimation(.easeOut(duration: 0.2)) { model.renamingVoice = nil } },
                    onSave: { voice, name in
                        if await model.nameVoice(voice, name: name) {
                            withAnimation(.easeOut(duration: 0.2)) { model.renamingVoice = nil }
                        } else {
                            model.renamingVoice = nil
                        }
                    },
                    onMerge: { from, into in
                        await model.mergeVoice(from, into: into)
                        withAnimation(.easeOut(duration: 0.2)) { model.renamingVoice = nil }
                    },
                    onAssign: { voice, person in
                        await model.assignToSavedVoice(voice, to: person)
                        withAnimation(.easeOut(duration: 0.2)) { model.renamingVoice = nil }
                    }
                )
                .zIndex(2)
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
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .top, spacing: 0) { header(session) }
            .safeAreaInset(edge: .bottom, spacing: 0) { askBar }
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
        let writing = session.outcome.status == "pending"
        let busy = writing || model.reprocessing != nil
        return HStack(spacing: 6) {
            if !deskLayout {
                Button { dismiss() } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 19, weight: .semibold))
                        .foregroundStyle(Theme.cyan)
                        .frame(width: 44, height: 44)
                        .sessionGlass(Circle())
                        .contentShape(Circle())
                }
                .sessionPress()
                .accessibilityLabel("Back")
            }

            SessionGlassTabs(items: SessionTab.allCases, value: model.tab) { model.changeTab($0) }

            overflowMenu(session, busy: busy)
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

    /// The header's overflow menu: write it up again, transcribe and write up again, rename, tag,
    /// and deleting the meeting.
    private func overflowMenu(_ session: SessionView, busy: Bool) -> some View {
        Menu {
            Button("Write it up again") { Task { await model.writeOutcome() } }
                .disabled(busy)
            if session.audioPath != nil {
                Button("Transcribe and write up again") { model.reprocess() }
                    .disabled(busy)
            }
            if model.partial {
                Button("Transcribe the rest") { Task { await model.transcribeRest() } }
                    .disabled(busy)
            }
            Button("Rename") { model.startRename() }
            Button {
                model.tagOpen = true
            } label: {
                if let tag = session.tag {
                    Text("Change the tag")
                    Text(tag)
                } else {
                    Text("Tag this meeting")
                }
            }
            Divider()
            Button("Delete this meeting", role: .destructive) { model.deleteAsked = true }
        } label: {
            Image(systemName: "ellipsis")
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Theme.foreground)
                .frame(width: 44, height: 44)
                .sessionGlass(Circle())
                .contentShape(Circle())
        }
        .accessibilityLabel("More")
    }

    // MARK: Ask

    /// The bottom bar: Send (a 54 pt glass circle, moved here from the header so the tabs get the
    /// width) and the Ask field. The question is typed on the Ask screen; tapping the field opens it.
    private var askBar: some View {
        HStack(spacing: 8) {
            sendButton
            askField
        }
        .padding(.horizontal, 20)
        .padding(.top, 40)
        .padding(.bottom, 14)
        .denseTypeSize()
        .background(
            LinearGradient(stops: [.init(color: SessionStyle.edgeOpaque, location: 0.4), .init(color: SessionStyle.edgeClear, location: 1)], startPoint: .bottom, endPoint: .top)
                .ignoresSafeArea(edges: .bottom)
        )
    }

    /// Opens the Send sheet (hosted by the share workstream; only the trigger lives here).
    private var sendButton: some View {
        Button {
            model.audio.pause()
            router.presentedSheet = .share(sessionId: sessionId)
        } label: {
            Image(systemName: "square.and.arrow.up")
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(Theme.cyan)
                .frame(width: 54, height: 54)
                .sessionGlass(Circle())
                .contentShape(Circle())
        }
        .sessionPress()
        .accessibilityLabel("Send")
    }

    private var askField: some View {
        Button {
            model.audio.pause()
            router.push(.ask(sessionId: sessionId))
        } label: {
            HStack(spacing: 10) {
                Text("Ask this meeting anything")
                    .font(Theme.body(15.5))
                    .foregroundStyle(Theme.dim)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "arrow.up")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(SessionStyle.onSunset)
                    .frame(width: 40, height: 40)
                    .background(Theme.sunset, in: Circle())
            }
            .padding(.leading, 18).padding(.trailing, 8)
            .frame(minHeight: 54)
            .sessionGlass(Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Ask this meeting")
    }
}

// MARK: - Glass tabs

/// The session's glass segmented control (SessionGlassTabs.tsx): a pill with a 3 pt inset; each segment is
/// 34 pt high, 13 semibold, and the selected one is `seg-on`. It fills the space between the header's
/// buttons.
private struct SessionGlassTabs: View {
    let items: [SessionTab]
    let value: SessionTab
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
                    Text(item.label)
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
