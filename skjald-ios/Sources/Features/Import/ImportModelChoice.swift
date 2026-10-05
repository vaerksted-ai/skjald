import Foundation

/// A speech model on the device that the Import sheet's Advanced options can pick for one import.
struct ImportModelOption: Equatable, Identifiable {
    let name: String
    let sizeMB: Int
    var id: String { name }
    /// "base (142 MB)" (ImportAudioDialog.tsx).
    var label: String { "\(name) (\(sizeMB) MB)" }
}

/// What the sheet may offer and what it sends (pure, so `scripts/test-import-model.sh` runs it on the Mac).
///
/// Only Whisper models can be chosen for a single import. The core keeps one registered engine for
/// live recording and import alike, and a per-request model is honoured only by Whisper
/// (`WhisperService.ensure_loaded`); Parakeet ignores it. Switching engine for one import would
/// change the engine for the next recording too, so that stays in Settings > Models. When Parakeet is
/// the registered engine the sheet offers no model and no language, as the web does.
enum ImportModelChoice {
    /// The provider name the core records for a Whisper model.
    static let whisperProvider = "localWhisper"

    /// The picker shows only with a real choice: Whisper registered, and at least two models on disk
    /// (a single one is what "Default" already means).
    static func showsModelPicker(parakeet: Bool, options: [ImportModelOption]) -> Bool {
        !parakeet && options.count > 1
    }

    /// `language`, `model` and `provider` for `ImportStart`. `model` nil is the engine's default.
    static func request(model: String?, parakeet: Bool, language: String) -> (language: String?, model: String?, provider: String?) {
        let lang: String? = (parakeet || language == "auto") ? nil : language
        guard !parakeet, let model, !model.isEmpty else { return (lang, nil, nil) }
        return (lang, model, whisperProvider)
    }

    /// The model still on offer after the list reloads; a model that has gone falls back to the default.
    static func valid(_ model: String?, in options: [ImportModelOption]) -> String? {
        guard let model, options.contains(where: { $0.name == model }) else { return nil }
        return model
    }
}
