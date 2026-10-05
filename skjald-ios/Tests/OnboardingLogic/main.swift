import Foundation

// Run with skjald-ios/scripts/test-onboarding-logic.sh. These pin the first-run copy and rules to
// frontend/src/lib/firstRun.ts: when the web copy changes, this should fail until the Swift port
// follows.

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}
func equal<T: Equatable>(_ a: T, _ b: T, _ message: String, line: Int = #line) {
    if a != b {
        failures += 1
        print("FAIL (line \(line)): \(message)\n  got:      \(a)\n  expected: \(b)")
    }
}

let phone = FirstRun.OnboardingDevice.iphone
let pad = FirstRun.OnboardingDevice.ipad

// Copy that names the device
equal(FirstRun.welcomeCopy(phone).title, "Meetings, remembered. On your phone only.", "iPhone title")
equal(FirstRun.welcomeCopy(pad).title, "Meetings, remembered. On your iPad only.", "iPad title")
equal(FirstRun.welcomeCopy(phone).calendar.body, "Skjald reads your calendar to show what is next. The events stay on this phone.", "calendar body")
equal(FirstRun.welcomeCopy(pad).apple, "Use the calendars on this iPad", "apple calendar button")
equal(FirstRun.welcomeCopy(phone).points.map(\.text),
      ["Record the room", "Read the outcome, ask it anything", "Send it where your work lives"], "intro points")

// Progress bar: four steps without a watch
equal(FirstRun.welcomeProgress(.intro), FirstRun.OnboardingProgressLabel(step: 1, of: 4, label: "Step 1 of 4"), "intro progress")
equal(FirstRun.welcomeProgress(.notifications).label, "Step 4 of 4", "last progress")

// The watch screen is there only while a watch is paired: five steps with one, four without
equal(FirstRun.welcomeStages(watchPaired: false), [.intro, .microphone, .calendar, .notifications], "stages without a watch")
equal(FirstRun.welcomeStages(watchPaired: true), [.intro, .microphone, .calendar, .notifications, .watch], "stages with a watch")
equal(FirstRun.welcomeProgress(.intro, watchPaired: true).label, "Step 1 of 5", "intro with a watch")
equal(FirstRun.welcomeProgress(.notifications, watchPaired: true).label, "Step 4 of 5", "reminders with a watch")
equal(FirstRun.welcomeProgress(.watch, watchPaired: true).label, "Step 5 of 5", "the watch screen")
equal(FirstRun.welcomeProgress(.watch).label, "Step 4 of 4", "the watch went away while its screen was up: still the last step")
equal(FirstRun.stageAfterReminders(watchPaired: true), .watch, "reminders lead to the watch screen when a watch is paired")
equal(FirstRun.stageAfterReminders(watchPaired: false), nil, "and straight on to the download when none is")

// Watch copy (firstRun.ts `watch`)
let watch = FirstRun.welcomeCopy(phone)
equal(watch.watch.title, "Record from your wrist.", "watch title")
equal(watch.watch.body, "If you wear an Apple Watch, Skjald installs on it. Recordings are saved on the watch and sent to the phone.", "watch body")
equal(watch.watch.points.map(\.text), ["Start from the meeting reminder", "Sent when the phone is near", "Skip this if you have no watch"], "watch points")
equal(watch.watch.points.map(\.n), ["01", "02", "03"], "watch point numbers")
equal(watch.installOnWatch, "Install on Apple Watch", "install button")
equal(watch.noWatch, "No watch", "no watch button")

// Microphone
equal(FirstRun.microphoneAnswer(true), .authorized, "granted")
equal(FirstRun.microphoneAnswer(false), .denied, "refused")
equal(FirstRun.microphoneAnswer(nil), .denied, "no answer is a refusal")
equal(FirstRun.welcomeView(microphone: .denied), .denied, "denied view")
equal(FirstRun.welcomeView(microphone: .notDetermined), .ask, "ask view")
equal(FirstRun.deniedCopy(phone, asked: true).actionLabel, "Check again", "asked then denied")
equal(FirstRun.deniedCopy(phone, asked: false).actionLabel, "Allow microphone", "never asked")
equal(FirstRun.deniedCopy(phone, asked: true).path, "Settings \u{2192} Skjald \u{2192} Microphone", "settings path")

// Phase
equal(FirstRun.installPhase(started: false, speech: .idle, outcome: .idle), .idle, "idle")
equal(FirstRun.installPhase(started: true, speech: .downloading, outcome: .downloading), .downloading, "downloading")
equal(FirstRun.installPhase(started: true, speech: .ready, outcome: .downloading), .speechReady, "speech ready, outcome still coming")
equal(FirstRun.installPhase(started: true, speech: .ready, outcome: .failed), .speechReady, "failed outcome never blocks")
equal(FirstRun.installPhase(started: true, speech: .ready, outcome: .ready), .ready, "ready")
equal(FirstRun.installPhase(started: true, speech: .ready, outcome: .skipped), .ready, "ready with outcome skipped")
equal(FirstRun.installPhase(started: true, speech: .failed, outcome: .ready), .failed, "failed")

// Strings
equal(FirstRun.installTitle(.idle, phone), "Getting the model onto your phone.", "install title")
equal(FirstRun.installTitle(.ready, phone), "Ready. Everything runs here.", "ready title")
equal(FirstRun.installBody(.ready, phone, outcome: .ready),
      "Both models live on this iPhone now. Turn the network off for good if you like; transcription and outcomes do not need it.", "ready body")
equal(FirstRun.installStage(.speechReady), "Speech model ready", "stage")

// Parts
let parts = [
    FirstRun.InstallPart(mb: 547, percent: 50, status: .downloading),
    FirstRun.InstallPart(mb: 1221, percent: 0, status: .idle),
]
equal(FirstRun.overallPercent(parts), 15, "weighted by size") // 273.5 of 1768
equal(FirstRun.installSize(.downloading, parts), "274 MB of 1.8 GB", "size while downloading")
equal(FirstRun.installSize(.idle, parts), "1.8 GB", "size idle")
let done = [FirstRun.InstallPart(mb: 547, percent: 100, status: .ready), FirstRun.InstallPart(mb: 1221, percent: 0, status: .skipped)]
equal(FirstRun.overallPercent(done), 100, "ready counts in full, skipped not at all")
equal(FirstRun.installSize(.ready, done), "547 MB on disk", "ready size")
equal(FirstRun.partLabel(parts[0]), "50%", "label downloading")
equal(FirstRun.partLabel(parts[1]), "Waiting", "label idle")
equal(FirstRun.partLabel(done[1]), "Set up later", "label skipped")
equal(FirstRun.installButton(.idle, percent: 0), FirstRun.InstallButton(label: "Download and continue", action: .start), "start button")
equal(FirstRun.installButton(.downloading, percent: 37).label, "Continue \u{00B7} downloading 37%", "continue button")
equal(FirstRun.installButton(.downloading, percent: 37).action, .open, "the person is not held on the screen while it downloads")
equal(FirstRun.installButton(.speechReady, percent: 90).action, .open, "open button")
equal(FirstRun.installButton(.failed, percent: 0).label, "Try again", "retry button")

// Options and sizes
equal(FirstRun.formatMb(670), "670 MB", "mb")
equal(FirstRun.formatMb(2614), "2.6 GB", "gb")
equal(FirstRun.formatMb(0), "", "unknown")
equal(FirstRun.summaryOption("qwen3.5:2b").sizeMb, 1221, "summary size")
equal(FirstRun.engineOption(provider: .localWhisper, model: "small-q5_1").name, "Whisper small (compact)", "engine name")
equal(FirstRun.engineOption(provider: .localWhisper, model: "unknown").name, "unknown", "unknown engine keeps its name")

// Errors
equal(FirstRun.categorizeDownloadError("Failed to start download: dns"), "Network error. Check your internet connection.", "network")
equal(FirstRun.categorizeDownloadError("Download failed with status: 503"), "Server error. The download is temporarily unavailable.", "server")
equal(FirstRun.categorizeDownloadError("Failed to write file: No space"), "Storage error. Check the free space on this device.", "storage")
equal(FirstRun.categorizeDownloadError("Invalid download: wrong size"), "The file did not verify. Please retry the download.", "invalid")
equal(FirstRun.categorizeDownloadError("odd"), "odd", "fallback")

if failures == 0 { print("onboarding logic: all checks passed") } else { print("\(failures) failure(s)"); exit(1) }
