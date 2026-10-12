import Foundation

/// What the Session and Processing screens ask the core to do. One definition for both screens
/// (the session and recording workstreams each wrote one; merged at integration). Every closure
/// defaults to a no-op so a screen builds and runs without the core behind it; `TimelineStore`
/// assigns the real ones when it opens the core (`OutcomeActions.wire(core:)`).
///
/// `writeOutcome` returns once the outcome is written (or throws); `outcome-written` /
/// `outcome-failed` and `retranscription-*` arrive as core events too, and the screens reload on them.
struct OutcomeActions {
    /// False until the core is behind the closures. While it is false Processing has no outcome to
    /// wait for, so it goes straight on to the session instead of showing reels that never end.
    var isWired = false
    /// Writes (or writes again) the outcome. `language` is the meeting's summary language, or nil to
    /// follow the transcript.
    var writeOutcome: (_ meetingId: String, _ language: String?) async throws -> Void = { _, _ in }
    /// Transcribes the part of the recording the transcript is missing (a partial transcript).
    var transcribeRest: (_ meetingId: String) async throws -> Void = { _ in }
    /// Transcribes the whole recording again in `language` (a code, or nil for automatic). The screen
    /// then calls `writeOutcome` when `retranscription-complete` arrives.
    var retranscribe: (_ meetingId: String, _ language: String?) async throws -> Void = { _, _ in }
    /// The session was opened from here (clears its "new" state).
    var markOpened: (_ meetingId: String) -> Void = { _ in }

    /// The implementation the screens use.
    static var current = OutcomeActions()

    /// Points the actions at the core. Called once, when the core is opened.
    static func wire(core: SkjaldCore) {
        let outcome = Intelligence.attach(to: core).outcome
        current = OutcomeActions(
            isWired: true,
            writeOutcome: { id, language in try await outcome.writeOutcome(meetingId: id, language: language) },
            transcribeRest: { id in
                await SpeechEngine.attach(to: core)
                try await outcome.transcribeRest(meetingId: id)
            },
            // Transcribes the whole recording again with the on-device speech engine and replaces the
            // transcript. The core returns once the job has started; the end is `retranscription-complete`.
            retranscribe: { id, language in
                if await MainActor.run(body: { RecordingModel.shared.phase != .idle }) {
                    throw OutcomeActionsError.notAvailable("Stop the recording before transcribing again.")
                }
                await SpeechEngine.attach(to: core)
                try await core.retranscribe(meetingId: id, language: language)
            },
            markOpened: { id in Task { try? await core.markMeetingOpened(meetingId: id) } }
        )
    }
}

enum OutcomeActionsError: LocalizedError {
    case notAvailable(String)

    var errorDescription: String? {
        switch self {
        case .notAvailable(let message): return message
        }
    }
}
