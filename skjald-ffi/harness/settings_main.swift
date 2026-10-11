import Foundation

// Exercises the Settings surface of the Rust core from Swift against a real (temporary) database and app data
// folder. Driven by scripts/test-swift-ffi-settings.sh; not part of any app. Prints "ok <name>" per check and exits 1
// on the first failure.
let path = CommandLine.arguments[1]

func check(_ name: String, _ condition: Bool) {
    if condition { print("ok \(name)") } else { print("FAIL \(name)"); exit(1) }
}

do {
    let core = try await openCore(dbPath: path)

    // Preferences kept in the app data folder.
    check("theme defaults to system", core.themePreference() == "system")
    check("theme is saved", try core.setThemePreference(theme: "dark") == "dark" && core.themePreference() == "dark")
    check("unknown theme falls back", try core.setThemePreference(theme: "sepia") == "system")
    check("voices are remembered by default", core.rememberVoices())
    try core.setRememberVoices(on: false)
    check("remember voices is saved", !core.rememberVoices())
    check("model downloads wait for Wi-Fi by default", core.modelsWifiOnly())
    try core.setModelsWifiOnly(on: false)
    check("the Wi-Fi switch is saved", !core.modelsWifiOnly())
    try core.setModelsWifiOnly(on: true)
    check("the Wi-Fi switch back on", core.modelsWifiOnly())
    check("4B Writer needs the 8 GB tier", modelMinRamMib(provider: "builtin-ai", name: "qwen3.5:4b") == 7 * 1024)
    check("2B Writer needs the 6 GB tier", modelMinRamMib(provider: "builtin-ai", name: "qwen3.5:2b") == 5 * 1024)
    check("1B Writer runs anywhere", modelMinRamMib(provider: "builtin-ai", name: "gemma3:1b") == nil)
    check("small Whisper runs anywhere", modelMinRamMib(provider: "localWhisper", name: "small-q5_1") == nil)
    check("outcome language is auto", core.outcomeLanguage() == nil)
    try core.setOutcomeLanguage(code: "da")
    check("outcome language is saved", core.outcomeLanguage() == "da")
    try core.setOutcomeLanguage(code: nil)
    check("outcome language back to auto", core.outcomeLanguage() == nil)
    check("spoken language is auto", core.spokenLanguage() == "auto")
    try core.setSpokenLanguage(language: "de")
    check("spoken language is saved", core.spokenLanguage() == "de")

    // Notifications.
    var prefs = core.notificationPrefs()
    check("reminder defaults to 5", prefs.reminder == "5" && prefs.importFinished)
    prefs.reminder = "off"
    prefs.importFinished = false
    let saved = try core.setNotificationPrefs(prefs: prefs)
    check("notification prefs are saved", saved.reminder == "off" && !saved.importFinished && core.notificationPrefs().reminder == "off")
    prefs.reminder = "7"
    do { _ = try core.setNotificationPrefs(prefs: prefs); check("a bad reminder is refused", false) } catch { check("a bad reminder is refused", true) }

    // Calendar choices.
    check("apple calendar is on by default", core.appleCalendarEnabled())
    try core.setAppleCalendarIncluded(id: "cal-1", included: true)
    check("calendar override is saved", core.appleCalendarOverrides().contains { $0.id == "cal-1" && $0.included })
    check("kind default", !core.calendarIncluded(kind: "birthday", explicit: nil) && core.calendarIncluded(kind: "birthday", explicit: true))

    // Database-backed settings.
    check("announce defaults to on", await core.announceBeforeRecording())
    let announceSaved = try await core.setAnnounceBeforeRecording(enabled: false)
    let announceNow = await core.announceBeforeRecording()
    check("announce is saved", !announceSaved && !announceNow)
    let consent = try await core.setConsentRegion(region: "de")
    check("germany is strict", consent.region == "DE" && consent.strict && consent.language == "de")

    let retention = try await core.retention()
    check("retention keeps everything by default", retention.audio == "keep" && retention.text == "keep")
    let changed = try await core.setRetention(audio: "30d", text: nil, deleteAudioAfterOutcome: true)
    check("retention is saved", changed.audio == "30d" && changed.deleteAudioAfterOutcome)
    let storage = try await core.storageSummary()
    check("storage is empty", storage.sessions == 0)

    // Vocabulary.
    let term = try await core.addVocabularyTerm(term: "  Bergman \n & Co ")
    check("term is normalised", term.term == "Bergman & Co")
    check("term is listed", try await core.vocabulary().count == 1)
    try await core.removeVocabularyTerm(id: term.id)
    check("term is removed", try await core.vocabulary().isEmpty)

    // Destinations.
    check("no destinations yet", try await core.sendToDestinations().isEmpty)
    let secret = core.generateWebhookSecret()
    check("secret is 64 hex characters", secret.count == 64)
    let destination = try await core.createDestination(name: "Zapier", url: "https://hooks.example.com/x", secret: secret,
                                                       sendTranscript: false, sendConsent: true)
    check("destination is created enabled", destination.enabled && !destination.sendTranscript)
    _ = try await core.setDestinationEnabled(id: destination.id, enabled: false)
    check("destination is switched off", try await core.sendToDestinations().first?.enabled == false)
    do { _ = try await core.createDestination(name: "Bad", url: "ftp://x", secret: secret, sendTranscript: false, sendConsent: true)
         check("a non-http url is refused", false) } catch { check("a non-http url is refused", true) }

    // Privacy.
    check("nothing to forget", try await core.forgetVoicePrints() == 0)
    do { _ = try await core.deleteEverything(confirmation: "delete"); check("the phrase is required", false) }
    catch { check("the phrase is required", true) }
    let wiped = try await core.deleteEverything(confirmation: " Delete Everything ")
    check("an empty device wipes cleanly", wiped.sessionsDeleted == 0 && wiped.sessionsHeld == 0)
    let search = try await core.erasureSearch(query: "Bergman")
    check("erasure search finds nothing", search.matches.isEmpty && search.voicePrints == 0)
    do { _ = try await core.erasureSearch(query: "B"); check("a one letter name is refused", false) }
    catch { check("a one letter name is refused", true) }
    check("no receipts", try await core.erasureReceipts().isEmpty)

    let facts = SettingsHostFacts(device: "iPhone15,2", deviceKind: "iPhone", passcodeSet: true, dataProtectionVerified: true)
    let record = try await core.processingRecord(facts: facts)
    check("record: encrypted by data protection", record.encryptedAtRest == true && record.encryptedAtRestBy == "dataProtection")
    check("record: on device, 30 days", record.processOn == "device" && record.retention.audio == "30d" && record.transcription.onDevice)
    let noPasscode = try await core.processingRecord(facts: SettingsHostFacts(device: "iPhone15,2", deviceKind: "iPhone", passcodeSet: false, dataProtectionVerified: true))
    check("record: no passcode says so", noPasscode.encryptedAtRest == false && noPasscode.encryptedAtRestBy == "passcode")
    let unknown = try await core.processingRecord(facts: SettingsHostFacts(device: "iPhone15,2", deviceKind: "iPhone", passcodeSet: true, dataProtectionVerified: nil))
    check("record: unverified makes no claim", unknown.encryptedAtRest == nil)
    check("voices list is empty", try await core.settingsVoices().isEmpty)
    print("DONE")
} catch {
    print("failed: \(error)")
    exit(1)
}
