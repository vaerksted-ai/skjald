import SwiftUI

/// What the rest of the app reads about the watch: the Settings status, and the participant card
/// the watch asked for. Fed by `WatchConnection`.
@MainActor
final class WatchState: ObservableObject {
    static let shared = WatchState()

    @Published var status: WatchRules.Status = .none
    /// The watch's request id while its participant card is open.
    @Published var consentRequestId: String?
    @Published var people: [ConsentParticipantState] = []
    @Published var region = "DK"

    /// Opens the card for a request (a second request replaces the first: the wearer started over).
    func openCard(_ id: String) {
        consentRequestId = id
        people = []
    }

    func closeCard(_ id: String? = nil) {
        guard id == nil || consentRequestId == id else { return }
        consentRequestId = nil
        people = []
    }
}

/// Starts the WatchConnectivity receiver, shows the participant card when the watch asks for one,
/// and opens a session when the watch's "Open on iPhone" arrives (Handoff or message).
/// Attach once to the root view: `.watchHost()`. Needs `TimelineStore` and `AppRouter` in the environment.
private struct WatchHostModifier: ViewModifier {
    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var state = WatchState.shared
    @Environment(\.scenePhase) private var scenePhase

    func body(content: Content) -> some View {
        content
            .task {
                let connection = WatchConnection.shared
                connection.onStatusChanged = { WatchState.shared.status = $0 }
                connection.onConsentRequested = { WatchState.shared.openCard($0) }
                connection.onConsentCancelled = { WatchState.shared.closeCard($0) }
                connection.onOpenSession = { [weak router] id in router?.push(.session(id: id)) }
                connection.onSessionImported = { [weak store] _ in Task { await store?.load() } }
                connection.start { [weak store] in
                    guard let store else { throw SkjaldError.Failed(message: "The app is closing") }
                    return try await store.coreHandle()
                }
                WatchState.shared.status = connection.status()
            }
            // "Open on iPhone" on the watch hands the app an activity (the message is the fallback
            // when the phone is reachable). NOT verified on a device.
            .onContinueUserActivity(WatchPhoneWire.openSessionActivity) { activity in
                if let id = activity.userInfo?["meetingId"] as? String { router.push(.session(id: id)) }
            }
            .onChange(of: scenePhase) { phase in
                if phase == .active {
                    WatchConnection.shared.resumeWhenInFront()
                    Task { await WatchConnection.shared.pushContext() }
                    state.status = WatchConnection.shared.status()
                }
            }
            .fullScreenCover(isPresented: Binding(
                get: { state.consentRequestId != nil },
                set: { if !$0 { state.closeCard() } })
            ) {
                WatchConsentCard(store: store)
            }
    }
}

extension View {
    func watchHost() -> some View { modifier(WatchHostModifier()) }
}

// MARK: The participant card

/// The watch asked for the participant card (strict jurisdictions): the same card the phone shows
/// before its own recording, with "n of m agreed" sent to the watch each time someone taps their name.
/// The watch starts when everyone has. Ported from `useWatchConsentRequests` and the card in
/// components/ios/recording/IosRecordingOverlays.tsx.
struct WatchConsentCard: View {
    let store: TimelineStore
    @ObservedObject private var state = WatchState.shared
    @State private var draft = ""
    @State private var settings: ConsentSettings?
    /// What leaves the phone when the meeting goes to Skjald Cloud; nil for a device meeting. Read from the core
    /// the way the phone's recording screen reads it (`CloudTake`).
    @State private var cloud: CloudSend?
    /// The Cloud answer is in. Until then the card shows no wording, so the region sentence never flashes first.
    @State private var cloudAnswered = false

    /// What the card says and what the consent record keeps: the same as the phone's announcement for this meeting.
    private var shownWording: RecordingConsentWording? {
        .forWatchCard(region: settings?.region ?? state.region, cloud: cloud, cloudAnswered: cloudAnswered)
    }

    var body: some View {
        let region = settings?.region ?? state.region
        let strict = settings?.strict ?? true
        let confirm = RecordingConsentRules.confirm(strict: strict, participants: state.people)
        return ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 20) {
                EyebrowText(text: "Your watch is asking")
                    .accessibilityAddTraits(.isHeader)
                if let wording = shownWording {
                    if !wording.text.isEmpty {
                        Text(wording.text)
                            .font(Theme.serif(28)).lineSpacing(28 * 0.1)
                            .foregroundStyle(Theme.foreground)
                            .environment(\.locale, Locale(identifier: wording.language))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let cloudLine = wording.cloudLine {
                        Text(cloudLine)
                            .font(Theme.serif(20)).lineSpacing(20 * 0.1)
                            .foregroundStyle(Theme.foreground)
                            .environment(\.locale, Locale(identifier: "en"))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Text(RecordingConsentRules.ruleLine(region: region, strict: strict))
                    .font(Theme.body(14)).lineSpacing(14 * 0.3)
                    .foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)

                if !state.people.isEmpty {
                    ParticipantFlow(spacing: 8) {
                        ForEach(state.people) { person in chip(person) }
                    }
                    .accessibilityLabel("Who is in the room")
                }
                HStack(spacing: 8) {
                    TextField("", text: $draft, prompt: Text("Add someone").foregroundColor(Theme.dim))
                        .font(Theme.body(16)).foregroundStyle(Theme.foreground)
                        .submitLabel(.done).onSubmit(add)
                        .accessibilityLabel("Add someone")
                        .padding(.horizontal, 16).frame(height: 44)
                        .recordingGlass(Capsule())
                    Button(action: add) {
                        Image(systemName: "plus").font(.system(size: 16, weight: .medium))
                            .foregroundStyle(Theme.foreground).frame(width: 44, height: 44)
                            .recordingGlass(Circle())
                    }
                    .accessibilityLabel("Add to the list")
                }

                Text(confirm.enabled ? "Everyone agreed. Press Record on your watch." : confirm.label)
                    .font(Theme.body(14, weight: .semibold))
                    .foregroundStyle(confirm.enabled ? Theme.cyan : Theme.pink)
                    .accessibilityAddTraits(.updatesFrequently)

                HStack(spacing: 10) {
                    GlassTextButton(label: "Cancel") { state.closeCard() }
                    SunsetTextButton(label: "Done", enabled: true) { state.closeCard() }
                }
                .padding(.top, 8)
            }
            .padding(.horizontal, 32).padding(.top, 60).padding(.bottom, 48)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.background.ignoresSafeArea())
        .foregroundStyle(Theme.foreground)
        .task {
            if let core = try? await store.coreHandle() {
                settings = await core.consentSettings()
                // The same question, with the same rules, as the phone's recording screen asks before its announcement.
                let attached = await SpeechEngine.attach(to: core)
                cloud = await CloudTake.read(core: core, speechModelPresent: attached?.modelPresent == true).cloudSend
                cloudAnswered = true
                // Tell the watch at once: with nobody on the card it is "0 of 0", which it never starts on.
                await report()
            }
        }
    }

    private func chip(_ person: ConsentParticipantState) -> some View {
        HStack(spacing: 0) {
            Button { change { RecordingConsentRules.toggle($0, person.name) } } label: {
                HStack(spacing: 8) {
                    ZStack {
                        Circle().strokeBorder(person.agreed ? Theme.pink : Theme.dim, lineWidth: 1.5)
                        if person.agreed {
                            Circle().fill(Theme.pink)
                            Image(systemName: "checkmark").font(.system(size: 9, weight: .heavy)).foregroundStyle(Color.white)
                        }
                    }
                    .frame(width: 16, height: 16)
                    Text(person.name).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                }
                .padding(.vertical, 9).padding(.leading, 10).padding(.trailing, 8)
                .contentShape(Rectangle())
            }
            .accessibilityValue(person.agreed ? "Agreed" : "Not yet")
            Button { change { RecordingConsentRules.remove($0, person.name) } } label: {
                Image(systemName: "xmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.dim)
                    .padding(.leading, 4).padding(.trailing, 12).frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Remove \(person.name)")
        }
        .background(Capsule().fill(person.agreed ? Theme.pink.opacity(0.18) : Theme.foreground.opacity(0.05)))
        .overlay(Capsule().strokeBorder(person.agreed ? Theme.pink : Theme.foreground.opacity(0.2), lineWidth: 0.5))
    }

    private func add() {
        let name = draft
        draft = ""
        change { RecordingConsentRules.add($0, name) }
    }

    private func change(_ edit: ([ConsentParticipantState]) -> [ConsentParticipantState]) {
        state.people = edit(state.people)
        Task { await report() }
    }

    /// The card's state to the core (which keeps the list so the recording's consent record names who
    /// agreed and answers with the tally) and on to the watch. The wording is what the card showed
    /// (`announced`: the Cloud line too) and `language` the language it was shown in (English for a Cloud
    /// meeting), so the consent record keeps both. Nothing is sent before the card has any to show.
    private func report() async {
        guard let id = state.consentRequestId, let wording = shownWording, let core = try? await store.coreHandle() else { return }
        let tally = core.watchConsentProgress(
            requestId: id,
            participants: state.people.map { WatchCardPerson(name: $0.name, agreed: $0.agreed) },
            wording: wording.announced,
            language: wording.language)
        WatchConnection.shared.sendConsentProgress(requestId: id, agreed: Int(tally.agreed), total: Int(tally.total))
    }
}
