import Foundation
import Network
import SwiftUI

extension Notification.Name {
    /// The account or plan changed (signed in, subscribed, restored): waiting takes should be tried.
    static let skjaldCloudAccountChanged = Notification.Name("skjald.cloud.account-changed")
    /// The set of takes waiting for Cloud, or the models to write them on the phone, changed.
    static let skjaldCloudWaitingChanged = Notification.Name("skjald.cloud.waiting-changed")
}

/// The Swift side of "Cloud fails for a Cloud-only person: keep the take and retry".
///
/// All decisions live in the core (`cloud/waiting.rs`): this only calls its one retry entry point at the right
/// moments (launch, foreground, a network change, a sign-in or plan change), settles uploads the service already
/// holds (`cloudResumePending`, which PR #81 added and nothing called), and publishes who waits and why for Home
/// and Processing. It never deletes anything.
@MainActor
final class CloudWaitingController: ObservableObject {
    static let shared = CloudWaitingController()

    /// Meeting id -> why it waits.
    @Published private(set) var reasons: [String: CloudWaitReason] = [:]
    /// "1.2 GB": the speech model and the writer this device is recommended, for the button on a waiting take.
    @Published private(set) var downloadSize: String?
    @Published private(set) var movingToPhone = Set<String>()

    private var monitor: NWPathMonitor?
    private var online: Bool?
    private var running = false
    private var again: CloudWaitCopy.Trigger?
    private var observers: [NSObjectProtocol] = []

    private init() {}

    var isEmpty: Bool { reasons.isEmpty }

    /// Starts watching the network and the account. Once; Home calls it when it appears.
    func start() {
        guard monitor == nil else { return }
        let monitor = NWPathMonitor()
        self.monitor = monitor
        monitor.pathUpdateHandler = { [weak self] path in
            let isOnline = path.status == .satisfied
            Task { @MainActor in
                guard let self else { return }
                let recovered = CloudWaitCopy.networkRecovered(wasOnline: self.online, isOnline: isOnline)
                self.online = isOnline
                if recovered { await self.retry(.network) }
            }
        }
        monitor.start(queue: DispatchQueue(label: "skjald.cloud.waiting.path"))
        observers.append(NotificationCenter.default.addObserver(forName: .skjaldCloudAccountChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in await self?.retry(.planChanged) }
        })
    }

    /// Looks at who waits, without trying anything.
    func refresh() async {
        guard let core = try? await RecordingCore.shared.core() else { return }
        await apply(core)
    }

    /// The core's retry entry point, then the uploads the service holds, then who still waits. Cheap when
    /// nothing waits; a call during a run is remembered and repeated once.
    func retry(_ trigger: CloudWaitCopy.Trigger) async {
        if running { again = trigger; return }
        running = true
        defer { running = false }
        var next: CloudWaitCopy.Trigger? = trigger
        while let current = next {
            again = nil
            if let core = try? await RecordingCore.shared.core() {
                _ = await core.cloudRetryWaiting(trigger: current.rawValue)
                _ = await core.cloudResumePending()
                await apply(core)
            }
            next = again
        }
    }

    private func apply(_ core: SkjaldCore) async {
        let list = await core.cloudWaitingMeetings()
        let next = Dictionary(list.map { ($0.meetingId, CloudWaitReason(word: $0.reason)) }, uniquingKeysWith: { a, _ in a })
        let changed = next != reasons
        reasons = next
        if !next.isEmpty, downloadSize == nil { downloadSize = await Self.offlineModelsSize(core) }
        if changed { NotificationCenter.default.post(name: .skjaldCloudWaitingChanged, object: nil) }
    }

    // MARK: Write it up on the phone

    /// "Download models to write it up on the phone": Cloud lets go of this take, which joins the takes waiting for
    /// the speech model (the same list onboarding's download releases), and the models start downloading in the
    /// system's background session. The writer comes first so the speech model's arrival finishes the take with both
    /// in place. The recording is not touched.
    func writeUpOnPhone(_ meetingId: String) async -> String? {
        guard !movingToPhone.contains(meetingId), let core = try? await RecordingCore.shared.core() else { return nil }
        movingToPhone.insert(meetingId)
        defer { movingToPhone.remove(meetingId) }
        do {
            try await core.cloudWriteUpOnPhone(meetingId: meetingId)
        } catch {
            return error.skjaldText
        }
        await apply(core)
        NotificationCenter.default.post(name: .skjaldCloudWaitingChanged, object: nil)
        let recommendation = recommendedModelsForLanguage(ramMib: OnboardingModel.deviceRamMib, language: OnboardingModel.phoneLanguage)
        Task.detached {
            for step in 0..<2 {
                do {
                    if step == 0 { try await core.downloadBuiltinModel(name: recommendation.summaryModel) }
                    else { try await core.downloadSpeechModel(provider: recommendation.transcriptProvider, name: recommendation.transcriptModel) }
                } catch {
                    // A model already here or already coming is fine; a real failure shows on Home's download card.
                    diagNote(category: "models", message: "download for a take waiting for Cloud: \(error.technicalText)")
                }
            }
        }
        return nil
    }

    private static func offlineModelsSize(_ core: SkjaldCore) async -> String? {
        let recommendation = recommendedModelsForLanguage(ramMib: OnboardingModel.deviceRamMib, language: OnboardingModel.phoneLanguage)
        var mb = 0.0
        if let record = (try? core.speechModels(provider: recommendation.transcriptProvider))?.first(where: { $0.name == recommendation.transcriptModel }) {
            if case .available = record.state {} else { mb += Double(record.sizeMb) }
        }
        if let record = ((try? await core.builtinModels()) ?? []).first(where: { $0.name == recommendation.summaryModel }) {
            if case .available = record.state {} else { mb += Double(record.sizeMb) }
        }
        let text = FirstRun.formatMb(mb)
        return text.isEmpty ? nil : text
    }
}
