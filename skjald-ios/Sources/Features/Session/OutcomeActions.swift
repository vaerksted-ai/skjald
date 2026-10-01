import Foundation

/// What the Session screen asks the intelligence workstream to do. Every closure defaults to a no-op
/// so the screen builds and runs before that side exists; integration assigns the real ones once at
/// launch:
///
///     OutcomeActions.current = OutcomeActions(
///         writeOutcome: { id, language in try await core.writeOutcome(meetingId: id, language: language) },
///         transcribeRest: { id in try await core.transcribeRest(meetingId: id) },
///         retranscribe: { id, language in ... })
///
/// Each should return once the work is *started*: progress and completion arrive as the core's
/// `outcome-written`, `outcome-failed` and `retranscription-*` events, and the screen reloads on them.
struct OutcomeActions {
    /// Writes (or writes again) the outcome. `language` is the meeting's summary language, or nil to
    /// follow the transcript.
    var writeOutcome: (_ meetingId: String, _ language: String?) async throws -> Void = { _, _ in }
    /// Transcribes the part of the recording the transcript is missing (a partial transcript).
    var transcribeRest: (_ meetingId: String) async throws -> Void = { _ in }
    /// Transcribes the whole recording again in `language` (a code, or nil for automatic). The screen
    /// then calls `writeOutcome` when `retranscription-complete` arrives.
    var retranscribe: (_ meetingId: String, _ language: String?) async throws -> Void = { _, _ in }

    /// The implementation the screens use.
    static var current = OutcomeActions()
}
