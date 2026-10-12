import Foundation

/// The ONNX engines (Parakeet and hviske speech-to-text, who spoke, voice prints) live in the Rust core.
/// This is the one place the app asks the core to switch them on.
///
/// * Speaker recognition needs nothing from Swift: the core starts it by itself after a take is
///   saved and after an audio import is saved, and `rename_speaker` enrols the voice.
/// * Parakeet is registered when it is the saved speech-to-text choice and its model is on the device. hviske (Danish) is
///   registered when "Use hviske for Danish" is on and its model is on the device; it does not replace Whisper, the
///   meeting's language picks the engine (see `skjald-core/src/engines/routing.rs`). Call `apply` again right after a speech model finishes downloading or the choice
///   changes (onboarding, Settings), since the model is not there at launch on a first run.
enum EnginesBootstrap {
    /// Loads and registers Parakeet or hviske when it is the saved choice. Does nothing for Whisper, so it can
    /// never undo another engine's registration. Runs off the main thread (loading takes seconds).
    static func apply(core: SkjaldCore) {
        Task.detached(priority: .utility) {
            BundledHviske.link(core: core)
            // Decides whether Whisper and hviske may both stay in memory (only on an 8 GB class phone).
            core.enginesSetDeviceRamMib(mib: ProcessInfo.processInfo.physicalMemory / (1024 * 1024))
            let saved = await core.enginesSavedChoice()
            diagNote(category: "engine", message: "launch: saved speech engine \(saved?.provider ?? "none") \(saved?.model ?? "")")
            do {
                // Registered, not loaded: an app that is only opened must not hold the model. It loads when a recording starts.
                let provider = try await core.enginesApplySavedChoiceLazy()
                NSLog("Skjald engines: saved speech engine = %@", provider ?? "none")
                diagNote(category: "engine", message: "launch: registered the saved choice (\(provider ?? "none")), \(ProcessMemory.footprintMB() ?? -1) MB in use")
            } catch {
                // A saved Parakeet whose model is not downloaded yet lands here; the person is not
                // told, the recording screen already says when no engine is available.
                NSLog("Skjald engines: the saved speech engine was not registered: %@", String(describing: error))
                diagNote(category: "engine", message: "launch: the saved speech engine was not registered: \(error)")
            }
        }
    }
}
