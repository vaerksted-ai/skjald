import SwiftUI
import UIKit

// `OutcomeActions` (write the outcome, transcribe the rest, mark opened) is defined in
// Features/Session/OutcomeActions.swift and wired to the core when it is opened.

/// Which tab the session should open on when Processing pushes it ("outcome" or "transcript", as the
/// web's `?tab=`). The session screen reads and clears it on appear; nothing reads it until
/// integration wires that.
enum SessionTabRequest {
    static var next: String?
}

// MARK: - The screen

/// What comes after Done or an import (design handoff v5): the reels while the outcome is written,
/// ending in the outcome itself. When the transcriber stopped early this is the Unfinished page
/// instead. Leaving is fine: the work runs in the Rust core. Ported from `IosProcessingScreen`,
/// `TranscriptionFailedView` and `Reels` (components/ios/recording/, components/processing/).
struct ProcessingScreen: View {
    let sessionId: String
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var plans = PlanModel.shared
    @ObservedObject private var cloudWaiting = CloudWaitingController.shared
    @State private var info: ProcessingInfo?
    @State private var failedToLoad = false

    /// The meetings whose first Done already opened the plan sheet, so it opens once per meeting.
    private static var planSheetShown = Set<String>()

    var body: some View {
        ZStack {
            #if DEBUG
            if let fake = debugView { fake } else { real }
            #else
            real
            #endif
        }
        .navigationBarBackButtonHidden(true)
        .toolbar(.hidden, for: .navigationBar)
        .task {
            #if DEBUG
            if sessionId.hasPrefix("debug-") { return }
            #endif
            do {
                let core = try await RecordingCore.shared.core()
                // A take waiting for Skjald Cloud is told apart before anything says "Unfinished".
                await cloudWaiting.refresh()
                info = try await core.processingInfo(meetingId: sessionId)
                await offerPlanToCloudOnly(core)
            } catch {
                // The session itself is always safe to open.
                openSession(replacing: true)
            }
        }
    }

    #if DEBUG
    /// `-skjaldRoute processing:debug-reels | debug-failed | debug-unfinished`: fake states for screenshots.
    private var debugView: AnyView? {
        switch sessionId {
        case "debug-reels":
            return AnyView(ProcessingReels(line: 1, length: "48:12"))
        case "debug-failed":
            return AnyView(ProcessingPage(
                eyebrow: "Unfinished",
                title: "The outcome could not be written.",
                message: ProcessingRules.outcomeFailedNote("No model is set up for outcomes.")
            ) {
                GlassTextButton(label: "Open the session") {}.fixedSize(horizontal: true, vertical: false)
                SunsetTextButton(label: "Write it again") {}
            })
        case "debug-unfinished":
            return AnyView(ProcessingPage(
                eyebrow: "Unfinished",
                title: ProcessingRules.unfinishedTitle(transcribedUntil: 1860),
                message: ProcessingRules.unfinishedBody(reason: "The speech model ran out of memory.", device: RecordingDevice.now),
                problem: nil
            ) {
                GlassTextButton(label: ProcessingRules.readPartialLabel(transcribedUntil: 1860)) {}
                SunsetTextButton(label: "Try again") {}
            })
        default:
            return nil
        }
    }
    #endif

    @ViewBuilder private var real: some View {
        ZStack {
            if let reason = cloudWaiting.reasons[sessionId] {
                CloudWaitingView(meetingId: sessionId, reason: reason)
            } else if let info {
                // Decided once, on arrival: Unfinished stays up while the rest is transcribed.
                if info.partial {
                    TranscriptionFailedView(meetingId: sessionId, initialInfo: info)
                } else {
                    OutcomeProgress(meetingId: sessionId, info: info)
                }
            } else {
                Theme.background.ignoresSafeArea()
            }
        }
        // The waiting ended (the upload began, or the take went to the phone): read the take again.
        .onChange(of: cloudWaiting.reasons[sessionId]) { next in
            guard next == nil else { return }
            Task {
                guard let core = try? await RecordingCore.shared.core() else { return }
                info = try? await core.processingInfo(meetingId: sessionId)
            }
        }
    }

    /// Someone who chose Cloud only in onboarding is asked to sign in and subscribe at their first Done (DECISIONS):
    /// until they do, the take stays on the device. Once per meeting; "Not now" on the sheet is respected.
    private func offerPlanToCloudOnly(_ core: SkjaldCore) async {
        guard !Self.planSheetShown.contains(sessionId), router.presentedSheet == nil else { return }
        let chosen = await core.cloudProcessOn().chosen
        let status = await core.cloudStatus()
        let hasPlan = status.tierName != nil || plans.plan.isPaid || status.tokenKind == "static"
        if PlanLogic.cloudOnlyNeedsPlan(chosen: chosen, signedIn: status.signedIn, hasPlan: hasPlan) {
            Self.planSheetShown.insert(sessionId)
            router.presentedSheet = .paywall
        }
    }

    private func openSession(replacing: Bool) {
        router.path = router.path.filter { $0 != .processing(id: sessionId) } + [.session(id: sessionId)]
    }
}

// MARK: - Writing the outcome

/// Said while the write-up is held because the phone locked or Skjald went to the background.
private struct WaitingForFrontBanner: View {
    var body: some View {
        Text("Waiting for Skjald to be open on screen. The write-up carries on where it stopped when you come back.")
            .font(Theme.body(14, weight: .semibold))
            .foregroundStyle(Theme.foreground)
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16).padding(.vertical, 12)
            .background(RoundedRectangle(cornerRadius: 14).fill(Theme.cyan.opacity(0.18)))
            .padding(.horizontal, 20).padding(.top, 12)
            .accessibilityAddTraits(.updatesFrequently)
    }
}

private enum OutcomeState: Equatable { case writing, written, failed }

private struct OutcomeProgress: View {
    let meetingId: String
    let info: ProcessingInfo
    @EnvironmentObject private var router: AppRouter
    @State private var outcome: OutcomeState = .writing
    @State private var error: String?
    @State private var startedAt = Date()
    @State private var place: WritePlace = .device
    /// The write failed only because the speech model is still downloading (the take has no transcript yet).
    @State private var waitingForModel = false
    /// The write-up is held until the phone is unlocked and Skjald is open on screen.
    @State private var waitingForFront = false
    @EnvironmentObject private var store: TimelineStore

    /// The outcome is written once per visit; a reload must not start it twice.
    private static var started = Set<String>()

    var body: some View {
        ZStack {
            if outcome == .failed && waitingForModel {
                ProcessingPage(
                    eyebrow: "Waiting",
                    title: ProcessingRules.waitingForModelTitle,
                    message: ProcessingRules.waitingForModelNote(device: RecordingDevice.now)
                ) {
                    GlassTextButton(label: "Open the session") { openSession() }
                        .fixedSize(horizontal: true, vertical: false)
                    SunsetTextButton(label: "Try now") { Task { await writeAfterModel() } }
                }
            } else if outcome == .failed {
                ProcessingPage(
                    eyebrow: "Unfinished",
                    title: "The outcome could not be written.",
                    message: ProcessingRules.outcomeFailedNote(error)
                ) {
                    GlassTextButton(label: "Open the session") { openSession() }
                        .fixedSize(horizontal: true, vertical: false)
                    SunsetTextButton(label: "Write it again") { Task { await write() } }
                }
            } else {
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    ProcessingReels(
                        line: ProcessingRules.writeUpLineIndex(
                            transcribing: false,
                            elapsedSeconds: context.date.timeIntervalSince(startedAt),
                            estimateSeconds: info.estimateSeconds
                        ),
                        length: RecordingClock.format(info.duration),
                        place: place,
                        large: UIDevice.current.userInterfaceIdiom == .pad
                    ) {
                        // Inline under the caption, not an overlay.
                        if outcome == .writing { CloudOfferCard(meetingId: meetingId, info: info) }
                    }
                }
            }
        }
        .overlay(alignment: .top) {
            if waitingForFront && outcome == .writing { WaitingForFrontBanner() }
        }
        .task {
            // The offer card's answer changes the place while this stays up.
            while !Task.isCancelled {
                await readPlace()
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
        }
        .task {
            if !OutcomeActions.current.isWired {
                // Nothing here can write an outcome yet: open the session as it is.
                openSession()
                return
            }
            if !Self.started.contains(meetingId) {
                Self.started.insert(meetingId)
                await write()
            }
        }
        .task {
            // Events make it prompt (`outcome-written`, `outcome-failed`).
            for await event in CoreEvents.shared.stream() {
                guard let payload = event.decode(OutcomePayload.self), payload.meetingId == meetingId else { continue }
                if event.name == "outcome-waiting" { waitingForFront = payload.waiting ?? false }
                if event.name == "outcome-written" {
                    waitingForFront = false
                    outcome = .written
                }
                if event.name == "outcome-failed" {
                    waitingForFront = false
                    outcome = .failed
                    error = payload.error
                    await checkWaitingForModel()
                }
            }
        }
        // It ends in the outcome.
        .onChange(of: outcome) { next in
            if next == .written { openSession() }
        }
        .animation(.easeOut(duration: 0.25), value: outcome)
    }

    private struct OutcomePayload: Decodable {
        let meetingId: String
        let error: String?
        /// Only on `outcome-waiting`: true while the write-up is held, false when it goes on.
        let waiting: Bool?
    }

    /// Where the write-up is made, as the core says now.
    private func readPlace() async {
        guard let core = try? await store.coreHandle() else { return }
        let on = await core.cloudProcessOn()
        let choice = await core.cloudMeetingChoice(meetingId: meetingId)
        place = WritePlace.resolve(chosen: on.chosen, effective: on.effective, available: on.available, meetingChoice: choice)
    }

    private func write() async {
        outcome = .writing
        error = nil
        waitingForModel = false
        startedAt = Date()
        do {
            try await OutcomeActions.current.writeOutcome(meetingId, nil)
            // The call returns once the outcome is written.
            if outcome == .writing { outcome = .written }
        } catch {
            outcome = .failed
            self.error = error.skjaldText
            await checkWaitingForModel()
        }
    }

    /// Whether this failure is only "the speech model is not here yet" (the take has no transcript).
    private func checkWaitingForModel() async {
        var present = true
        if let core = try? await store.coreHandle() {
            present = await SpeechEngine.attach(to: core)?.modelPresent == true
        }
        waitingForModel = ProcessingRules.waitsForSpeechModel(error: error, modelPresent: present)
    }

    /// The model may have arrived since: transcribe the take from its first second, then write the outcome.
    private func writeAfterModel() async {
        outcome = .writing
        error = nil
        waitingForModel = false
        startedAt = Date()
        do {
            if let core = try? await store.coreHandle() { await SpeechEngine.attach(to: core) }
            try await OutcomeActions.current.transcribeRest(meetingId)
            try await OutcomeActions.current.writeOutcome(meetingId, nil)
            if outcome == .writing { outcome = .written }
        } catch {
            outcome = .failed
            self.error = error.skjaldText
            await checkWaitingForModel()
        }
    }

    private func openSession() {
        OutcomeActions.current.markOpened(meetingId)
        router.path = router.path.filter { $0 != .processing(id: meetingId) } + [.session(id: meetingId)]
    }
}

// MARK: - Unfinished

/// Unfinished (design handoff v5): the transcriber stopped before the end of the recording. One
/// inline page: what happened in a sentence, and two actions. "Read 31 min" opens what there is;
/// "Try again" transcribes only the rest (the reels show while it works), then the outcome is
/// written from the whole transcript and opened.
private struct TranscriptionFailedView: View {
    let meetingId: String
    @State var initialInfo: ProcessingInfo
    @EnvironmentObject private var router: AppRouter

    private enum RestPhase: Equatable { case idle, running, done, error }
    @State private var restPhase: RestPhase = .idle
    @State private var restError: String?
    @State private var writing = false
    @State private var writeError: String?

    var body: some View {
        let info = initialInfo
        let length = info.audioDuration ?? info.duration
        ZStack {
            if restPhase == .running || writing || (restPhase == .done && writeError == nil) {
                ProcessingReels(
                    line: writing ? 1 : 0,
                    length: RecordingClock.format(length),
                    large: UIDevice.current.userInterfaceIdiom == .pad
                )
            } else {
                ProcessingPage(
                    eyebrow: "Unfinished",
                    title: ProcessingRules.unfinishedTitle(transcribedUntil: info.transcribedUntil),
                    message: ProcessingRules.unfinishedBody(reason: info.failureReason, device: RecordingDevice.now),
                    problem: writeError ?? (restPhase == .error ? restError : nil)
                ) {
                    GlassTextButton(label: ProcessingRules.readPartialLabel(transcribedUntil: info.transcribedUntil)) {
                        open(tab: "transcript")
                    }
                    SunsetTextButton(label: "Try again") { Task { await tryAgain() } }
                }
            }
        }
        .task {
            // Progress, completion and errors of the rest, from the core.
            for await event in CoreEvents.shared.stream() {
                guard let payload = event.decode(RestPayload.self), payload.meetingId == meetingId, restPhase == .running else { continue }
                switch event.name {
                case "retranscription-complete":
                    restPhase = .done
                    await restIsIn()
                case "retranscription-error":
                    restError = payload.error
                    restPhase = .error
                default:
                    break
                }
            }
        }
        .animation(.easeOut(duration: 0.25), value: restPhase)
    }

    private struct RestPayload: Decodable {
        let meetingId: String
        let error: String?
    }

    private func tryAgain() async {
        guard restPhase != .running else { return }
        restError = nil
        writeError = nil
        restPhase = .running
        do {
            try await OutcomeActions.current.transcribeRest(meetingId)
        } catch {
            guard restPhase == .running else { return }
            restError = error.skjaldText
            restPhase = .error
        }
    }

    /// The rest is in: take the new numbers, then write the outcome from all of it and open it.
    private func restIsIn() async {
        if let core = try? await RecordingCore.shared.core(), let next = try? await core.processingInfo(meetingId: meetingId) {
            initialInfo = next
        }
        guard OutcomeActions.current.isWired else {
            open(tab: "outcome")
            return
        }
        writing = true
        do {
            try await OutcomeActions.current.writeOutcome(meetingId, nil)
            open(tab: "outcome")
        } catch {
            writeError = ProcessingRules.outcomeFailedNote(error.skjaldText)
            writing = false
        }
    }

    /// Pushes the session, so Back returns to Unfinished.
    private func open(tab: String) {
        OutcomeActions.current.markOpened(meetingId)
        SessionTabRequest.next = tab
        router.push(.session(id: meetingId))
    }
}

// MARK: - Waiting for Skjald Cloud

/// A take Skjald Cloud could not write up yet (Cloud only, decided 11 Oct 2026): the recording stays on the phone and
/// is sent by itself as soon as it can be. Says why, in the words Home's row uses, and offers the phone instead. It
/// never says Unfinished and has no "Try again": there is nothing for the person to retry.
private struct CloudWaitingView: View {
    let meetingId: String
    let reason: CloudWaitReason
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var controller = CloudWaitingController.shared
    @ObservedObject private var plans = PlanModel.shared
    @State private var problem: String?
    /// The plan name the service reports, for a plan bought on the web or by another device.
    @State private var tierName: String?

    var body: some View {
        let unlimited = PlanLogic.isUnlimited(tierName: tierName, storePlan: plans.plan)
        let page = CloudWaitCopy.page(reason, device: RecordingDevice.now, unlimited: unlimited)
        ProcessingPage(eyebrow: page.eyebrow, title: page.title, message: page.message, problem: problem) {
            VStack(alignment: .leading, spacing: 10) {
                if let label = page.planButton {
                    SunsetTextButton(label: label) { router.presentedSheet = .paywall }
                }
                // The phone instead: starts the model download through the usual background session.
                Button {
                    Task { problem = await controller.writeUpOnPhone(meetingId) }
                } label: {
                    Text(CloudWaitCopy.downloadAction(size: controller.downloadSize))
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Theme.foreground)
                        .multilineTextAlignment(.leading)
                        .padding(.horizontal, 22).padding(.vertical, 14)
                        .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                        .recordingGlass(RoundedRectangle(cornerRadius: 28, style: .continuous))
                        .opacity(controller.movingToPhone.contains(meetingId) ? 0.5 : 1)
                }
                .buttonStyle(PressScaleStyle(scale: 0.98))
                .disabled(controller.movingToPhone.contains(meetingId))
                Button { router.popToRoot() } label: {
                    Text("Back to Home")
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Theme.muted)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .accessibilityLabel("Back to Home")
            }
        }
        .task {
            guard let core = try? await RecordingCore.shared.core() else { return }
            tierName = await core.cloudStatus().tierName
        }
    }
}
