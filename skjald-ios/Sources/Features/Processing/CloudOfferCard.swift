import SwiftUI
import UIKit

/// "Done in about a minute instead." (design handoff v2 3a, T-13): shown on the write-up screen while a long meeting
/// is written up on the phone, when write-ups are set to Ask each time. The answer is stored on that meeting
/// (`cloudSetMeetingChoice`) and decides how it is written up; the other meetings are not touched.
///
/// What it says leaves the phone is what the core does (`route_write`): a meeting that already has a transcript sends
/// the transcript text (`POST /v1/outcomes`) and keeps the audio; only a meeting with no transcript uploads audio.
///
/// A write-up on the phone cannot be cancelled. "Use Cloud for this one" starts a second, cloud write-up; the core
/// keeps whichever outcome is saved last by start time, so the cloud one replaces the phone's, but the phone keeps
/// working until it ends. The card is therefore only worth showing early, and it disappears once answered.
///
/// Signed out, "Use Cloud for this one" opens the plan sheet and carries on with this meeting when the sheet closes
/// signed in with a plan.
struct CloudOfferCard: View {
    let meetingId: String
    let info: ProcessingInfo

    @EnvironmentObject private var router: AppRouter
    @EnvironmentObject private var store: TimelineStore
    @ObservedObject private var plans = PlanModel.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var shown = false
    @State private var waitingForPlan = false
    @State private var problem: String?

    var body: some View {
        Group {
            if shown {
                VStack(alignment: .leading, spacing: 6) {
                    EyebrowText(text: "Skjald Cloud", color: Theme.cyan)
                    Text("Done in about a minute instead.")
                        .font(Theme.body(18, weight: .bold)).tracking(-0.3)
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Text(PlanLogic.offerBody(hasTranscript: info.transcribedUntil != nil, device: RecordingDevice.now))
                        .font(Theme.body(14)).lineSpacing(3).foregroundStyle(Theme.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    if let problem {
                        Text(problem).font(Theme.body(13.5)).foregroundStyle(Theme.pink)
                            .accessibilityAddTraits(.updatesFrequently)
                    }
                    HStack(spacing: 8) {
                        Button { Task { await useCloud() } } label: {
                            Text("Use Cloud for this one")
                                .font(Theme.body(14, weight: .semibold)).foregroundStyle(Color.white)
                                .padding(.horizontal, 20).frame(minHeight: 44)
                                .background(Capsule().fill(Theme.sunset))
                        }
                        Button { Task { await keepOnPhone() } } label: {
                            Text("Keep on phone")
                                .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                                .padding(.horizontal, 18).frame(minHeight: 44)
                                .recordingGlass(Capsule())
                        }
                    }
                    .buttonStyle(PressScaleStyle(scale: 0.98))
                    .padding(.top, 10)
                }
                .padding(18)
                .frame(maxWidth: 480, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(Theme.glass))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
                .padding(.horizontal, 20).padding(.bottom, 24)
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .bottom)))
                .accessibilityElement(children: .contain)
            }
        }
        .animation(.easeOut(duration: 0.2), value: shown)
        .task { await decide() }
        .onChange(of: router.presentedSheet) { sheet in
            guard sheet == nil, waitingForPlan else { return }
            waitingForPlan = false
            Task { await useCloudIfConnected() }
        }
    }

    private func decide() async {
        guard let core = try? await store.coreHandle() else { return }
        let mode = await core.cloudProcessOn().chosen
        let answered = await core.cloudMeetingChoice(meetingId: meetingId) != nil
        let ram = ProcessInfo.processInfo.physicalMemory / 1_048_576
        shown = PlanLogic.offersCloud(mode: mode, answered: answered, minutes: info.duration / 60, ramMib: ram)
    }

    private func useCloud() async {
        guard let core = try? await store.coreHandle() else { return }
        let status = await core.cloudStatus()
        if !status.signedIn || (status.tierName == nil && !plans.plan.isPaid && status.tokenKind != "static") {
            waitingForPlan = true
            router.presentedSheet = .paywall
            return
        }
        await send(core)
    }

    /// After the sheet closed: carry on only if the person is now connected.
    private func useCloudIfConnected() async {
        guard let core = try? await store.coreHandle(), await core.cloudProcessOn().available else { return }
        await send(core)
    }

    private func send(_ core: SkjaldCore) async {
        problem = nil
        do {
            try await core.cloudSetMeetingChoice(meetingId: meetingId, cloud: true)
            shown = false
            try await OutcomeActions.current.writeOutcome(meetingId, nil)
        } catch {
            shown = true
            problem = error.skjaldText
        }
    }

    private func keepOnPhone() async {
        shown = false
        guard let core = try? await store.coreHandle() else { return }
        try? await core.cloudSetMeetingChoice(meetingId: meetingId, cloud: false)
    }
}
