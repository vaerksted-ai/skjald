import Foundation

// Exercises the onboarding half of the core from Swift: first-launch status, recommendations,
// model listing, completing. No network: downloads are covered by the core's own tests (a local
// HTTP server). Driven by scripts/test-swift-onboarding-ffi.sh; not part of any app.

var failures = 0
func check(_ condition: Bool, _ message: String) {
    print(condition ? "ok   \(message)" : "FAIL \(message)")
    if !condition { failures += 1 }
}

let path = CommandLine.arguments[1]
do {
    let core = try await openCore(dbPath: path)

    check(core.onboardingNeeded(), "a fresh database needs onboarding")
    check(core.onboardingStatus() == nil, "nothing saved yet")

    // Recommendations follow the device's RAM (the same thresholds as the Tauri app).
    let small = recommendedModels(ramMib: 2_900)
    check(small.transcriptProvider == "localWhisper" && small.transcriptModel == "small-q5_1" && small.summaryModel == "gemma3:1b",
          "3 GB phone gets small-q5_1 and gemma3:1b")
    let six = recommendedModels(ramMib: 5_700)
    check(six.transcriptModel == "large-v3-turbo-q5_0" && six.summaryModel == "qwen3.5:2b", "6 GB phone")
    let eight = recommendedModels(ramMib: 7_600)
    check(eight.summaryModel == "qwen3.5:4b", "8 GB phone gets qwen3.5:4b")

    // Model listings.
    let whisper = try core.speechModels(provider: "localWhisper")
    check(whisper.count >= 12, "the Whisper catalogue lists \(whisper.count) models")
    check(whisper.allSatisfy { if case .missing = $0.state { return true } else { return false } }, "none on disk")
    check(whisper.contains { $0.name == "small-q5_1" && $0.sizeMb == 181 }, "small-q5_1 is 181 MB")
    let parakeet = try core.speechModels(provider: "parakeet")
    check(parakeet.count == 2, "two Parakeet models")
    do { _ = try core.speechModels(provider: "deepgram"); check(false, "unknown provider throws") } catch { check(true, "unknown provider throws") }
    check(!core.speechModelReady(provider: "localWhisper", name: "small-q5_1"), "small-q5_1 not ready")
    check(!core.cancelSpeechDownload(provider: "localWhisper", name: "small-q5_1"), "nothing to cancel")

    let builtin = try await core.builtinModels()
    check(builtin.map(\.name).sorted() == ["gemma3:1b", "gemma3:4b", "qwen3.5:2b", "qwen3.5:4b"], "four outcome models")
    let ready = try await core.builtinModelReady(name: "qwen3.5:2b", refresh: true)
    check(!ready, "outcome model not ready")
    let best = try await core.bestBuiltinModel()
    check(best == nil, "no outcome model on disk")

    // Progress is saved and read back, in the desktop app's shape.
    try core.saveOnboardingStatus(status: OnboardingStatus(
        version: "1.0", completed: false, currentStep: 2, parakeet: "not_downloaded", summary: "not_downloaded",
        selectedSummaryModel: "qwen3.5:2b", selectedTranscriptProvider: "localWhisper", selectedTranscriptModel: "small-q5_1"))
    let saved = core.onboardingStatus()
    check(saved?.currentStep == 2 && saved?.selectedTranscriptModel == "small-q5_1", "status round trip")
    check(core.onboardingNeeded(), "still needed while incomplete")

    // Completing saves the choices to the database and marks onboarding done.
    try await core.completeOnboarding(summaryModel: "qwen3.5:2b", transcriptProvider: "localWhisper",
                                      transcriptModel: "small-q5_1", deviceRamMib: 5_700)
    check(!core.onboardingNeeded(), "complete: onboarding is no longer needed")
    let done = core.onboardingStatus()
    check(done?.completed == true && done?.summary == "downloaded" && done?.selectedSummaryModel == "qwen3.5:2b", "completed status")

    // The first-run choice ("Where should Skjald do the work?") is its own field: absent until Continue, kept
    // by later saves of the status, refused when it is neither value.
    try core.resetOnboarding()
    check(core.onboardingStatus()?.firstRunChoice == nil, "no first-run choice before Continue")
    try core.onboardingSetFirstRunChoice(choice: "cloud_only")
    check(core.onboardingStatus()?.firstRunChoice == "cloud_only", "cloud only is recorded")
    check(core.onboardingNeeded(), "the choice alone does not complete onboarding")
    try core.saveOnboardingStatus(status: OnboardingStatus(
        version: "1.0", completed: false, currentStep: 3, parakeet: "not_downloaded", summary: "not_downloaded",
        selectedSummaryModel: nil, selectedTranscriptProvider: "localWhisper", selectedTranscriptModel: "small-q5_1",
        firstRunChoice: core.onboardingStatus()?.firstRunChoice))
    check(core.onboardingStatus()?.firstRunChoice == "cloud_only" && core.onboardingStatus()?.currentStep == 3, "a later save keeps it")
    do { try core.onboardingSetFirstRunChoice(choice: "laptop"); check(false, "an unknown choice throws") } catch { check(true, "an unknown choice throws") }
    try core.onboardingSetFirstRunChoice(choice: "phone")
    check(core.onboardingStatus()?.firstRunChoice == "phone", "phone replaces it")
    // Nothing is recorded, so nothing waits for a model.
    let waiting = try await core.onboardingSessionsWaitingForModel()
    check(waiting.isEmpty, "no session waits for a model")

    // Skipping the outcome model is recorded.
    try await core.completeOnboarding(summaryModel: nil, transcriptProvider: nil, transcriptModel: nil, deviceRamMib: 2_900)
    let skipped = core.onboardingStatus()
    check(skipped?.summary == "skipped" && skipped?.selectedTranscriptModel == "small-q5_1", "skipped outcome model, recommended speech model for 3 GB")

    try core.resetOnboarding()
    check(core.onboardingNeeded(), "reset: needed again")
} catch {
    print("failed: \(error)")
    exit(1)
}
if failures > 0 { print("\(failures) failure(s)"); exit(1) }
print("OK")
