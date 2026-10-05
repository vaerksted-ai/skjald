import Foundation

/// The pure parts of the Danish model download (`HviskeDownloadModel`), so they run on the Mac without the app
/// (`scripts/test-hviske-download.sh`).
enum HviskeDownloadLogic {
    static let sizeLabel = "about 740 MB"

    /// `model-download-progress` as the core sends it. hviske's carries `provider: "hviske"`; Whisper's has none.
    struct Progress: Decodable, Equatable {
        let modelName: String
        let provider: String?
        let progress: Int
    }

    /// The percent a progress event reports for the Danish model, nil for any other model's event.
    static func percent(json: String) -> Int? {
        guard let p = try? JSONDecoder().decode(Progress.self, from: Data(json.utf8)), p.provider == "hviske" else { return nil }
        return min(100, max(0, p.progress))
    }

    /// What the person is told when a download ends, by the core's `code`. Nil: nothing to say (done, or the person cancelled).
    static func message(code: String, text: String) -> String? {
        switch code {
        case "done", "cancelled": return nil
        case "sign_in": return "Sign in to Skjald Cloud first (Settings, Skjald Cloud), then download the Danish model."
        case "not_allowed": return text.isEmpty ? "The Danish model is only available to design partners. Ask us for access." : text
        case "not_offered": return "This service does not offer the Danish model."
        default: return text.isEmpty ? "The Danish model could not be downloaded. Try again." : text
        }
    }

    /// The download button is live only when the engine is in this build, the model is not there yet and none is running.
    static func canStart(engineInBuild: Bool, installed: Bool, downloading: Bool) -> Bool {
        engineInBuild && !installed && !downloading
    }

    static func progressLabel(_ percent: Int) -> String {
        percent <= 0 ? "Starting…" : "Downloading… \(percent)%"
    }
}
