import Foundation

/// What the session and recording screens call to write an outcome or transcribe the rest of a
/// recording. Those workstreams own the `OutcomeActions` protocol their screens call through (with
/// a no-op default); at integration it is satisfied with this:
///
///     OutcomeActions(write: { try await service.writeOutcome(meetingId: $0, language: $1) },
///                    transcribeRest: { try await service.transcribeRest(meetingId: $0) })
///
/// Both return once the work has started (or failed to start, with a plain message). Their end is
/// the core's `outcome-written` / `outcome-failed` and `retranscription-*` events (`CoreEvents`).
struct CoreOutcomeService: Sendable {
    let core: SkjaldCore

    /// Writes (or rewrites) the session's outcome in the background. `language` is the meeting's
    /// summary language (its override, else the detected transcript language); nil follows the
    /// transcript.
    func writeOutcome(meetingId: String, language: String?) async throws {
        // A 4 GB phone cannot hold the speech model and the on-device outcome model together: right
        // after a take the speech model is still resident and the outcome model's context fails to
        // allocate ("Unable to create the llama context"). Free it first; it reloads on next use.
        // Critically hot: wait rather than push the phone further (a write-up is two to fifteen minutes of full load).
        let load = DeviceLoadReader.current
        if RuntimeSafeguards.deferWriteUp(load) {
            diagNote(category: "memory", message: "write-up deferred: thermal state \(load.thermal)")
            throw OutcomeDeferred()
        }
        MemoryWatch.writeUpStarted()
        defer { MemoryWatch.writeUpEnded() }
        let before = ProcessMemory.footprintMB() ?? -1
        let freed = core.speechEngineRelease()
        diagNote(category: "memory", message: "write-up: \(before) MB in use, \(ProcessMemory.footprintMB() ?? -1) MB after freeing the speech models (freed: \(freed))")
        try await core.writeOutcome(meetingId: meetingId, language: language)
    }

    /// "Transcribe the rest": appends only the audio the transcript is missing. Fails with a plain
    /// message until a transcription engine is registered with the core (recording workstream).
    func transcribeRest(meetingId: String) async throws {
        try await core.transcribeRest(meetingId: meetingId)
    }
}

/// The write-up did not start because the phone is too hot. Its text is what the screen shows.
struct OutcomeDeferred: LocalizedError {
    var errorDescription: String? { RuntimeSafeguards.deferredMessage }
}

enum Intelligence {
    /// Call once after opening the core: gives the core the on-device model (the llama.cpp
    /// generator, or a stub that refuses plainly while llama.framework is not linked) and returns
    /// the Ask and outcome services to put in the environment / hand to the screens.
    static func attach(to core: SkjaldCore) -> (ask: CoreAskService, outcome: CoreOutcomeService) {
        core.setLlmGenerator(generator: SkjaldLlmGenerator())
        return (CoreAskService(core: core), CoreOutcomeService(core: core))
    }
}
