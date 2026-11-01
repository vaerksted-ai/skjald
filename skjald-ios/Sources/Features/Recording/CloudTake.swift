import Foundation

/// Where a take's write-up is made and what leaves the phone for it, read from the core. The recording screen
/// and the Watch participant card both ask here, so the announcement says the same thing on both.
struct CloudTake {
    let writePlace: WritePlace
    /// The take is only recorded and goes to Skjald Cloud (or waits for it) instead of being heard here.
    let recordsOnly: Bool
    /// What leaves the phone when the take goes to Skjald Cloud, which the announcement says; nil when nothing does.
    let cloudSend: CloudSend?

    /// `speechModelPresent` is `modelPresent` of what `SpeechEngine.attach(to:)` returned for this core.
    static func read(core: SkjaldCore, speechModelPresent: Bool) async -> CloudTake {
        let processOn = await core.cloudProcessOn()
        let place = WritePlace.resolve(chosen: processOn.chosen, effective: processOn.effective, available: processOn.available)
        // Cloud only (or Cloud with no speech model here): the take is only recorded. If Cloud cannot take it when
        // Stop is pressed (offline, signed out, no plan) it waits on the phone and is retried; it never fails.
        // A speech model on the phone: Whisper's, or a registered hviske / Parakeet.
        let engines = core.enginesStatus()
        let onnxEngine = engines.parakeetLoaded != nil || engines.hviskeLoaded != nil
        let modelHere = onnxEngine || speechModelPresent
        let recordsOnly = RecordingRules.recordsOnlyForCloud(chosen: processOn.chosen, modelPresent: modelHere)
        return CloudTake(
            writePlace: place,
            recordsOnly: recordsOnly,
            cloudSend: RecordingRules.cloudSend(place: place, recordsOnly: recordsOnly, modelPresent: modelHere))
    }
}
