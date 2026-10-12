import Foundation

// The pure parts of the Danish model download (Sources/Features/Settings/HviskeDownloadLogic.swift).
// Run: scripts/test-hviske-download.sh

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}

@main
struct Tests {
    static func main() {
        // Progress: only the Danish model's events count.
        check(HviskeDownloadLogic.percent(json: #"{"modelName":"hviske-v5-tiny","provider":"hviske","progress":42}"#) == 42, "hviske progress")
        check(HviskeDownloadLogic.percent(json: #"{"modelName":"base","progress":42}"#) == nil, "a Whisper event has no provider")
        check(HviskeDownloadLogic.percent(json: #"{"modelName":"x","provider":"parakeet","progress":42}"#) == nil, "another provider")
        check(HviskeDownloadLogic.percent(json: #"{"modelName":"h","provider":"hviske","progress":250}"#) == 100, "clamped high")
        check(HviskeDownloadLogic.percent(json: #"{"modelName":"h","provider":"hviske","progress":-3}"#) == 0, "clamped low")
        check(HviskeDownloadLogic.percent(json: "not json") == nil, "garbage")

        // Messages by code.
        check(HviskeDownloadLogic.message(code: "done", text: "") == nil, "done says nothing")
        check(HviskeDownloadLogic.message(code: "cancelled", text: "Cancelled") == nil, "cancelled says nothing")
        check(HviskeDownloadLogic.message(code: "sign_in", text: "x")?.contains("Settings, Skjald Cloud") == true, "sign in points at Settings")
        check(HviskeDownloadLogic.message(code: "not_allowed", text: "Only design partners.") == "Only design partners.", "the service's own sentence")
        check(HviskeDownloadLogic.message(code: "not_allowed", text: "")?.contains("design partners") == true, "a default for not allowed")
        check(HviskeDownloadLogic.message(code: "not_offered", text: "")?.contains("does not offer") == true, "not offered")
        check(HviskeDownloadLogic.message(code: "failed", text: "The download stalled.") == "The download stalled.", "failure text")
        check(HviskeDownloadLogic.message(code: "failed", text: "")?.contains("Try again") == true, "failure default")
        check(HviskeDownloadLogic.message(code: "surprise", text: "odd") == "odd", "an unknown code shows its text")

        // The button.
        check(HviskeDownloadLogic.canStart(engineInBuild: true, installed: false, downloading: false), "can start")
        check(!HviskeDownloadLogic.canStart(engineInBuild: false, installed: false, downloading: false), "no engine in the build")
        check(!HviskeDownloadLogic.canStart(engineInBuild: true, installed: true, downloading: false), "already installed")
        check(!HviskeDownloadLogic.canStart(engineInBuild: true, installed: false, downloading: true), "already running")

        check(HviskeDownloadLogic.progressLabel(0) == "Starting…" && HviskeDownloadLogic.progressLabel(37) == "Downloading… 37%", "labels")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
