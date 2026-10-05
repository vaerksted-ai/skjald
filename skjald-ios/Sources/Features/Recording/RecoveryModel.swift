import Foundation
import SwiftUI

/// Crash recovery for Home's "Your recording was recovered" card (TranscriptRecovery.tsx; design handoff
/// v5.1, Recovery > Crash). A take is saved as a session only at Stop, so a recording that was cut
/// short (the app was killed, the phone ran out of battery) is a folder with a growing WAV, its
/// markers and notes. The core finds those (`recordingRecoverableTakes`); "Write it up" makes the
/// session of one, transcribes the audio that survived with the on-device speech engine and writes
/// the outcome, then opens it; "Discard" deletes it. With several the card handles the oldest and says
/// how many more wait.
@MainActor
final class RecoveryModel: ObservableObject {
    enum Busy: Equatable { case write, discard }

    @Published private(set) var takes: [RecoverableTakeRecord] = []
    @Published private(set) var busy: Busy?
    @Published private(set) var error: String?
    /// The take being written up. It stays on the card while it is transcribed, even though its
    /// session already exists and the core no longer lists it.
    @Published private(set) var working: RecoverableTakeRecord?

    /// What the card is about: the one being written up, else the oldest waiting.
    var current: RecoverableTakeRecord? { working ?? takes.first }
    /// How many more are waiting (not counting the current one).
    var more: Int { max(0, takes.count - (working == nil ? 1 : 0)) }

    /// Called with the session id and whether it is finished (outcome written) or needs the
    /// Unfinished page (Processing).
    var onOpen: ((_ meetingId: String, _ finished: Bool) -> Void)?

    /// Whether the card may be shown: not while a take is being recorded (its own folder is never
    /// offered, but the screen is not Home then anyway) and not before the core answers.
    func refresh() async {
        guard busy == nil else { return }
        guard let core = try? await RecordingCore.shared.core() else { return }
        takes = await core.recordingRecoverableTakes()
    }

    /// Whole minutes that were saved, at least 1 (the web's `savedMinutes`).
    static func savedMinutes(_ take: RecoverableTakeRecord) -> Int {
        max(1, Int((take.savedSeconds / 60).rounded()))
    }

    /// "Skjald closed unexpectedly during Standup. The first 31 minutes were saved." The web's copy.
    static func message(_ take: RecoverableTakeRecord, more: Int) -> String {
        var text = "Skjald closed unexpectedly during \(take.title). The first \(savedMinutes(take)) minutes were saved."
        if more > 0 { text += " \(more) more \(more == 1 ? "is" : "are") waiting." }
        return text
    }

    func writeItUp() async {
        guard busy == nil, let take = takes.first else { return }
        busy = .write
        error = nil
        working = take
        var meetingId: String?
        do {
            let core = try await RecordingCore.shared.core()
            let id = try await core.recordingRecoverTake(id: take.id)
            meetingId = id
            takes.removeAll { $0.id == take.id }
            try await transcribe(core: core, meetingId: id)
            try await OutcomeActions.current.writeOutcome(id, nil)
            finishWriting()
            CompactionQueue.shared.resume()
            onOpen?(id, true)
        } catch {
            finishWriting()
            if let meetingId {
                // The session exists and nothing is lost: Processing's Unfinished page says what
                // happened and offers "Try again".
                CompactionQueue.shared.resume()
                onOpen?(meetingId, false)
            } else {
                self.error = "That did not work. Your recording is still here; try again."
            }
        }
    }

    func discard() async {
        guard busy == nil, let take = takes.first else { return }
        busy = .discard
        error = nil
        do {
            let core = try await RecordingCore.shared.core()
            try core.recordingDiscardTake(id: take.id)
            takes.removeAll { $0.id == take.id }
        } catch {
            self.error = "Could not discard it. Try again."
        }
        busy = nil
    }

    private func finishWriting() {
        busy = nil
        working = nil
    }

    /// Transcribes the whole recovered recording and waits for it: the core returns once the job has
    /// started, the end is `retranscription-complete` or `-error` for this session.
    private func transcribe(core: SkjaldCore, meetingId: String) async throws {
        guard OutcomeActions.current.isWired else { throw RecoveryError.transcription("Transcribing is not available yet.") }
        let events = CoreEvents.shared.stream()
        try await OutcomeActions.current.retranscribe(meetingId, nil)
        for await event in events {
            guard let payload = event.decode(Payload.self), payload.meetingId == meetingId else { continue }
            if event.name == "retranscription-complete" { return }
            if event.name == "retranscription-error" { throw RecoveryError.transcription(payload.error ?? "The transcription did not finish.") }
        }
        throw RecoveryError.transcription("The transcription did not finish.")
    }

    private struct Payload: Decodable {
        let meetingId: String
        let error: String?
    }

    enum RecoveryError: LocalizedError {
        case transcription(String)
        var errorDescription: String? {
            switch self { case .transcription(let m): return m }
        }
    }
}

extension Notification.Name {
    /// A take that never reached Stop is now on disk (posted by the debug launch option that plants
    /// one); Home refreshes its recovery card.
    static let skjaldTakeRecoverable = Notification.Name("skjald.takeRecoverable")
}
