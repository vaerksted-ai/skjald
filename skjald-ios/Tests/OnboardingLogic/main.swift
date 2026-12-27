import Foundation

// Run with skjald-ios/scripts/test-onboarding-logic.sh. These pin the first-run copy and rules (design handoff
// iOS review v2, screens 2a, 2d, 2b): one button, a choice with nothing selected, the microphone as the only
// permission, and a download that never blocks.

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

// 2a: one button, the promise under it, no "Not now", no step counters
let welcome = FirstRun.welcomeCopy(phone)
equal(welcome.title, "Meetings, remembered. On your phone only.", "iPhone title")
equal(FirstRun.welcomeCopy(pad).title, "Meetings, remembered. On your iPad only.", "iPad title")
equal(welcome.getStarted, "Get started", "the one button")
equal(welcome.promise, "No account needed \u{00B7} Nothing uploaded", "the promise line (drawn uppercase)")
equal(FirstRun.welcomeCopy(phone, cloudOffered: true).promise, "No account needed \u{00B7} Uploaded only if you choose Cloud", "with the Cloud card offered the promise does not say nothing is uploaded")
check(!welcome.promise.hasPrefix("No account \u{00B7}"), "the promise says an account is not needed, never that there is none")
equal(welcome.points.map(\.text), ["Record the room", "Read the outcome, ask it anything", "Send it where your work lives"], "intro points")
check(!welcome.body.contains("Nothing is uploaded"), "the promise is the mono line, not part of the body")
let allCopy = [welcome.title, welcome.body, welcome.getStarted, welcome.promise, welcome.microphone.title, welcome.microphone.body,
               welcome.continueLabel]
check(allCopy.allSatisfy { !$0.contains("Step ") && !$0.contains("Not now") && !$0.contains("!") }, "no step counter, no Not now, no exclamation mark")

// The screens: three, in order; a relaunch returns to the saved one
equal(FirstRun.Screen.allCases, [.intro, .choose, .microphone], "three screens")
equal(FirstRun.screen(savedStep: nil), .intro, "nothing saved starts at the beginning")
equal(FirstRun.screen(savedStep: 1), .intro, "saved on the first screen")
equal(FirstRun.screen(savedStep: 2), .choose, "saved on the choose screen: back there")
equal(FirstRun.screen(savedStep: 3), .microphone, "saved on the microphone screen")
equal(FirstRun.screen(savedStep: 6), .microphone, "a step from the old flow lands on the last screen")
equal(FirstRun.screen(savedStep: 0), .intro, "step zero is the start")

// 2d: where the work happens
let choose = FirstRun.chooseCopy(phone, downloadMb: 547 + 1221, cloudPrice: "49,00 kr.")
equal(choose.title, "Where should Skjald do the work?", "choose title")
equal(choose.lede, "You can change this any time in Settings, or per meeting.", "choose lede")
equal(choose.options.map(\.choice), [.phone, .cloudOnly], "two cards, phone first")
equal(choose.options[0].title, "On this phone", "phone card")
equal(choose.options[0].tag, "Free", "phone is free")
equal(choose.options[0].body, "Nothing leaves the phone. Works offline. Downloads about 1.8 GB of models in the background.", "phone card body")
equal(choose.options[1].title, "Skjald Cloud only", "cloud card")
equal(choose.options[1].tag, "From 49,00 kr./mo", "the store's own price")
equal(choose.options[1].body, "No download. Faster write-ups on any phone. Audio is uploaded, written up, then deleted. Needs a Skjald Cloud plan.", "cloud card body")
let phoneOnly = FirstRun.chooseCopy(phone, downloadMb: 1900, cloudPrice: "49,00 kr.", cloudOffered: false)
equal(phoneOnly.options.map(\.choice), [.phone], "Cloud plans hidden: only the phone card")
equal(phoneOnly.options[0].tag, "Free", "the Free tag stays")
equal(phoneOnly.options.contains { $0.title.contains("Cloud") || ($0.tag ?? "").contains("kr") }, false, "no Cloud card, no price on first run")
equal(FirstRun.chooseCopy(pad, downloadMb: 181 + 1019, cloudPrice: nil).options[0].body,
      "Nothing leaves the iPad. Works offline. Downloads about 1.2 GB of models in the background.", "iPad names itself")
equal(FirstRun.chooseCopy(phone, downloadMb: 600, cloudPrice: nil).options[0].body.contains("about 600 MB"), true, "under a gigabyte in MB")
equal(FirstRun.chooseCopy(phone, downloadMb: 0, cloudPrice: nil).options[0].body,
      "Nothing leaves the phone. Works offline. Downloads the models in the background.", "no size claimed before the core answered")
// Why a phone with less memory starts small, said at first run (reported memory: 4 GB phone ~3.7 GiB, 3 GB phone ~2.8 GiB, 6 GB ~5.6 GiB)
equal(FirstRun.memoryNote(phone, deviceMib: 3800),
      "This phone has 4 GB of memory, so it starts with the small speech model. The large one is under Settings, Models.", "4 GB phone says why")
equal(FirstRun.memoryNote(phone, deviceMib: 2900),
      "This phone has 3 GB of memory, so it starts with the small speech model. Transcription can be slow, and a long meeting may stop.", "3 GB phone says why")
equal(FirstRun.memoryNote(phone, deviceMib: 5700), nil, "a 6 GB phone says nothing")
equal(FirstRun.memoryNote(phone, deviceMib: nil), nil, "unknown memory says nothing")
equal(FirstRun.chooseCopy(phone, downloadMb: 0, cloudPrice: nil, deviceMib: 3800).options[0].body.hasSuffix("The large one is under Settings, Models."), true, "the note is on the phone card")
// Device classes: D and E are told the phone is small and carry on on it; the Cloud card waits for plans to be for sale
equal(FirstRun.DeviceClass(letter: "d"), .d, "the core's letter, any case")
equal(FirstRun.DeviceClass(letter: "Z"), nil, "an unknown letter is no class")
equal([FirstRun.DeviceClass.a, .b, .c, .d, .e].map(\.isWeak), [false, false, false, true, true], "only D and E are weak")
equal(FirstRun.cloudCardShown(cloudPlansForSale: false, deviceClass: .c), false, "class C: no Cloud card while plans are not for sale")
equal(FirstRun.cloudCardShown(cloudPlansForSale: false, deviceClass: nil), false, "unknown class: no Cloud card")
equal(FirstRun.cloudCardShown(cloudPlansForSale: false, deviceClass: .d), false, "class D: no Cloud card while plans are not for sale")
equal(FirstRun.cloudCardShown(cloudPlansForSale: false, deviceClass: .e), false, "class E: no Cloud card while plans are not for sale")
equal(FirstRun.cloudCardShown(cloudPlansForSale: true, deviceClass: .a), true, "plans for sale: everyone")
equal(FirstRun.cloudCardShown(cloudPlansForSale: true, deviceClass: .d), true, "plans for sale: a weak device too")
let weakCopy = FirstRun.chooseCopy(phone, downloadMb: 1200, cloudPrice: nil, cloudOffered: false, deviceMib: 2900, deviceClass: .d)
equal(weakCopy.options.map(\.choice), [.phone], "class D continues on the phone with Cloud plans off")
equal(weakCopy.options[0].body.contains("too small to write up meetings on itself"), true, "the phone card is honest")
equal(weakCopy.options[0].body.contains("a long meeting may stop") || weakCopy.options[0].body.contains("a long one may stop"), true, "it says a long meeting may stop")
equal(weakCopy.options[0].body.contains("Cloud"), false, "no mention of Cloud while it is not for sale")
equal(weakCopy.options.contains { $0.title.contains("Cloud") || ($0.tag ?? "").contains("kr") }, false, "no Cloud card and no price")
let weakCloud = FirstRun.chooseCopy(phone, downloadMb: 1200, cloudPrice: nil, cloudOffered: true, deviceMib: 2900, deviceClass: .d)
equal(weakCloud.options.map(\.choice), [.phone, .cloudOnly], "class D sees both cards once plans are for sale")
equal(weakCloud.options[1].body.contains("too small to write up meetings itself"), true, "the Cloud card says why")
equal(weakCloud.options[1].body.contains("free"), false, "no free allowance is promised before the service says so")
equal(weakCloud.options[0].body.contains("Skjald Cloud does the rest"), true, "the phone card names Cloud when it is offered")
equal(FirstRun.chooseCopy(phone, downloadMb: 1200, cloudPrice: nil, cloudOffered: false, deviceMib: 3800, deviceClass: .c).options.map(\.choice), [.phone], "class C keeps the phone card only")
equal(FirstRun.weakDeviceNote(phone, deviceClass: .b, deviceMib: 5700), nil, "no weak note on a class B phone")
equal(FirstRun.chooseCopy(phone, downloadMb: 1, cloudPrice: nil).options[1].tag, nil, "no price line until the store has answered")
equal(FirstRun.chooseCopy(phone, downloadMb: 1, cloudPrice: "  ").options[1].tag, nil, "a blank price is no price")
equal(FirstRun.priceTag("49,00 kr."), "From 49,00 kr./mo", "price tag")
equal(FirstRun.priceTag(nil), nil, "no price")
equal(FirstRun.canContinue(nil), false, "Continue is disabled until a card is picked")
equal(FirstRun.canContinue(.phone), true, "phone enables Continue")
equal(FirstRun.canContinue(.cloudOnly), true, "cloud only enables Continue")
equal(FirstRun.downloadsModels(.phone), true, "on this phone downloads")
equal(FirstRun.downloadsModels(.cloudOnly), false, "cloud only downloads nothing")
equal(FirstRun.Choice.phone.rawValue, "phone", "the core's value for phone")
equal(FirstRun.Choice.cloudOnly.rawValue, "cloud_only", "the core's value for cloud only")
equal(FirstRun.Choice(rawValue: "cloud_only"), .cloudOnly, "read back from the core")

// 2b: the microphone is the only permission; both answers go on
equal(FirstRun.microphoneAnswer(true), .authorized, "granted")
equal(FirstRun.microphoneAnswer(false), .denied, "refused")
equal(FirstRun.microphoneAnswer(nil), .denied, "no answer is a refusal")
equal(FirstRun.welcomeView(microphone: .denied), .denied, "denied view")
equal(FirstRun.welcomeView(microphone: .notDetermined), .ask, "ask view")
equal(FirstRun.staysOnDeniedView(before: .notDetermined, after: .denied), false, "a refusal at the first ask still goes to Home")
equal(FirstRun.staysOnDeniedView(before: .notDetermined, after: .authorized), false, "allowed goes to Home")
equal(FirstRun.staysOnDeniedView(before: .denied, after: .authorized), false, "allowed after Check again goes to Home")
equal(FirstRun.staysOnDeniedView(before: .denied, after: .denied), true, "Check again with iOS still saying no stays")
equal(welcome.microphone.title, "One permission: the microphone.", "microphone title")
// App Review 5.1.1(iv): one neutral Continue before the system prompt; no "Allow microphone", no "Later" / "Not now"
equal(welcome.continueLabel, "Continue", "the microphone screen's one button")
check(!welcome.continueLabel.lowercased().contains("allow"), "no custom Allow wording before the system prompt")
equal(FirstRun.deniedCopy(phone, asked: true).actionLabel, "Check again", "asked then denied")
equal(FirstRun.deniedCopy(phone, asked: false).actionLabel, "Continue", "never asked")
equal(FirstRun.deniedCopy(phone, asked: true).path, "Settings \u{2192} Skjald \u{2192} Microphone", "settings path")
equal(FirstRun.deniedCopy(phone, asked: true).skip, "Continue without recording", "the way on without recording")

// The download card
equal(FirstRun.downloadTitle, "Getting the speech model", "card title")
equal(FirstRun.downloadBody, "Downloading in the background. Carry on: you can record before it finishes.", "card body")
equal(FirstRun.downloadNotNeeded, "No download needed \u{00B7} written up in Skjald Cloud", "cloud only card")
equal(FirstRun.downloadNotNeeded(hasPlan: true), FirstRun.downloadNotNeeded, "cloud only card with a plan")
equal(FirstRun.downloadNotNeeded(hasPlan: false), "No download. Recordings wait on this phone until you have a plan.", "cloud only card, no plan")
equal(FirstRun.downloadPaused, "Paused \u{00B7} will retry on Wi-Fi", "paused")
equal(FirstRun.downloadRetry, "Retry", "retry")
equal(FirstRun.downloadMeta(model: "Whisper large", doneMb: 65.6, totalMb: 547), "Whisper large \u{00B7} 66 of 547 MB \u{00B7} Wi-Fi", "meta line")
equal(FirstRun.downloadMeta(model: "Whisper large", doneMb: 900, totalMb: 547), "Whisper large \u{00B7} 547 of 547 MB \u{00B7} Wi-Fi", "done never passes the total")
equal(FirstRun.downloadMeta(model: "Parakeet", doneMb: 0, totalMb: 0), "Parakeet \u{00B7} Wi-Fi", "no total known")
equal(FirstRun.speechModelLabel(provider: .localWhisper, model: "large-v3-turbo-q5_0"), "Whisper large", "large label")
equal(FirstRun.speechModelLabel(provider: .localWhisper, model: "small-q5_1"), "Whisper small", "small label")
equal(FirstRun.speechModelLabel(provider: .parakeet, model: "parakeet-tdt-0.6b-v3-int8"), "Parakeet", "parakeet label")
equal(FirstRun.waitingForModel(0), nil, "nothing waiting, nothing said")
equal(FirstRun.waitingForModel(1), "1 meeting waiting for the model", "one waiting")
equal(FirstRun.waitingForModel(3), "3 meetings waiting for the model", "several waiting")

// Takes that waited for the model are finished as soon as it is in place, including at launch
equal(FirstRun.shouldFinishWaitingTakes(waiting: 2, modelReady: true, running: false), true, "waiting takes and a model: finish them")
equal(FirstRun.shouldFinishWaitingTakes(waiting: 0, modelReady: true, running: false), false, "nothing waits")
equal(FirstRun.shouldFinishWaitingTakes(waiting: 2, modelReady: false, running: false), false, "no model yet: they keep waiting")
equal(FirstRun.shouldFinishWaitingTakes(waiting: 2, modelReady: true, running: true), false, "one run at a time")

// Parts
let parts = [
    FirstRun.InstallPart(mb: 547, percent: 50, status: .downloading),
    FirstRun.InstallPart(mb: 1221, percent: 0, status: .idle),
]
equal(FirstRun.overallPercent(parts), 15, "weighted by size") // 273.5 of 1768
let done = [FirstRun.InstallPart(mb: 547, percent: 100, status: .ready), FirstRun.InstallPart(mb: 1221, percent: 0, status: .skipped)]
equal(FirstRun.overallPercent(done), 100, "ready counts in full, skipped not at all")
equal(FirstRun.overallPercent([FirstRun.InstallPart(mb: 0, percent: 40, status: .downloading)]), 0, "unknown size is zero")
equal(FirstRun.downloadedMb([FirstRun.InstallPart(mb: 547, percent: 12, status: .downloading)]).rounded(), 66, "mb done")

// Options and sizes
equal(FirstRun.formatMb(670), "670 MB", "mb")
equal(FirstRun.formatMb(2614), "2.6 GB", "gb")
equal(FirstRun.formatMb(0), "", "unknown")
equal(FirstRun.summaryOption("qwen3.5:2b").sizeMb, 1221, "summary size")
equal(FirstRun.engineOption(provider: .localWhisper, model: "small-q5_1").name, "Whisper small (compact)", "engine name")
equal(FirstRun.engineOption(provider: .localWhisper, model: "unknown").name, "unknown", "unknown engine keeps its name")
// The size shown on the choose screen is the RAM-recommended speech model plus the Writer (core records: 6 GB phone).
equal(FirstRun.engineOption(provider: .localWhisper, model: "large-v3-turbo-q5_0").sizeMb + FirstRun.summaryOption("qwen3.5:2b").sizeMb, 1768, "fallback size, 6 GB phone")

// Errors
equal(FirstRun.categorizeDownloadError("Failed to start download: dns"), "Network error. Check your internet connection.", "network")
equal(FirstRun.categorizeDownloadError("Download failed with status: 503"), "Server error. The download is temporarily unavailable.", "server")
equal(FirstRun.categorizeDownloadError("Failed to write file: No space"), "Storage error. Check the free space on this device.", "storage")
equal(FirstRun.categorizeDownloadError("Invalid download: wrong size"), "The file did not verify. Please retry the download.", "invalid")
equal(FirstRun.categorizeDownloadError("odd"), "odd", "fallback")

if failures == 0 { print("onboarding logic: all checks passed") } else { print("\(failures) failure(s)"); exit(1) }
