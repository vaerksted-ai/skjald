import Foundation

/// Speech-to-text on the phone. The engine is Whisper (whisper.cpp with Metal and CoreML) running
/// inside the Rust library, so there is no inference code here: this only registers it with a core
/// and asks it to load its model early.
///
/// What it serves once registered: the live transcript of every take (the core feeds each utterance
/// to it), importing audio, "Transcribe the rest" and "Transcribe again". The model file is the one
/// onboarding downloaded. With no model on the device everything keeps working as before and the
/// transcript is simply empty; `status.modelPresent` says which it is.
enum SpeechEngine {
    /// Registers Whisper with `core` (the recording engine is per core; the importer and the
    /// "transcribe the rest" seam are shared by the process). Safe to call again; cheap, because the
    /// model is only loaded on first use. Returns what the engine is, or nil when this build has no
    /// speech engine or registering failed.
    @discardableResult
    static func attach(to core: SkjaldCore) async -> SpeechEngineStatus? {
        try? await core.speechEngineEnable(model: nil)
    }

    /// Loads the model now so the first words of a take are not late. Ignores the failure of a device
    /// with no model; the live transcript then stays empty.
    static func preload(core: SkjaldCore) {
        Task.detached(priority: .utility) {
            try? await core.speechEnginePreload()
        }
    }
}
