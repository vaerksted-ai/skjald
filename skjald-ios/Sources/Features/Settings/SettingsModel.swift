import Foundation
import LocalAuthentication
import SwiftUI
import UIKit
import UserNotifications

/// The Settings workstream's door onto the Rust core, and the state the Settings list shows.
///
/// Pages keep their own state and call `core()`; this object holds only what more than one screen reads
/// (the list's grey values, the footer, the toast).
@MainActor
final class SettingsModel: ObservableObject {
    static let shared = SettingsModel()

    /// Integration hook: set this to hand Settings the app's one `SkjaldCore` instead of opening a second
    /// handle on the same database file.
    static var coreProvider: (() async throws -> SkjaldCore)?

    private var opened: SkjaldCore?

    /// The same database file `TimelineStore` opens.
    nonisolated static var databaseURL: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("SkjaldNative", isDirectory: true)
            .appendingPathComponent("skjald.sqlite")
    }

    func core() async throws -> SkjaldCore {
        if let provider = Self.coreProvider { return try await provider() }
        if let opened { return opened }
        let core = try await openCore(dbPath: Self.databaseURL.path)
        core.setEventListener(listener: CoreEvents.shared)
        opened = core
        return core
    }

    // MARK: Toast (the web's sonner)
    @Published var toast: String?
    private var toastTask: Task<Void, Never>?

    func show(_ message: String) {
        toast = message
        toastTask?.cancel()
        toastTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            if !Task.isCancelled { self?.toast = nil }
        }
    }

    func message(_ error: Error) -> String {
        if let e = error as? SkjaldError, case .Failed(let message) = e { return message }
        return String(describing: error)
    }

    // MARK: List summary (useSettingsSummary)
    @Published var themePreference = "system"
    @Published var destinationsValue = ""
    @Published var calendarValue = SettingsCopy.calendarValue([])
    @Published var privacyValue = ""
    @Published var record: ProcessingRecord?
    @Published var meetingCount: UInt64?
    // The values of the rows the list gained in the T-16 pass (`SettingsValues`).
    @Published var modelsValue = ""
    @Published var writeUpValue = ""
    @Published var storageValue = ""
    @Published var remindersValue = ""
    @Published var speakersValue = ""
    @Published var diagnosticsValue = ""
    /// The Skjald Cloud account, as the list shows it. `nil` until the core has answered.
    @Published var account: AccountSummary?

    /// Read again whenever the list is back in front, so a switch turned on in "Send to" shows in the list.
    func loadSummary() async {
        guard let handle = try? await self.core() else { return }
        themePreference = handle.themePreference()
        async let destinations = try? handle.sendToDestinations()
        async let retention = try? handle.retention()
        async let storage = try? handle.storageSummary()
        async let processing = try? handle.processingRecord(facts: SettingsDevice.facts())
        let d = await destinations, r = await retention, s = await storage, rec = await processing
        if let d { destinationsValue = SettingsCopy.destinationsValue(d) }
        if let r { privacyValue = SettingsCopy.privacyValue(r.audio) }
        if let s { meetingCount = s.sessions }
        self.record = rec
        let apple = await AppleCalendarAccess.shared.status()
        let appleOn = apple == .authorized && handle.appleCalendarEnabled()
        await CalendarAccounts.shared.reload()
        calendarValue = SettingsCopy.calendarValue((appleOn ? ["Apple"] : []) + CalendarAccounts.shared.connectedShortNames)
        await loadPhoneValues(handle)
        account = AccountSummary(await handle.cloudStatus())
    }

    /// THIS PHONE (models in use, where write-ups happen, the models' size) and the values of Reminders, Speakers and
    /// Diagnostics. Each is read on its own, so one that fails leaves the others.
    private func loadPhoneValues(_ handle: SkjaldCore) async {
        let processOn = await handle.cloudProcessOn()
        let saved = await handle.enginesSavedChoice()
        let chosenWriter = await handle.builtinChosenModel()
        let writers = (try? await handle.builtinModels()) ?? []
        let writer = SettingsValues.writerName(displayName: writers.first { $0.name == chosenWriter }?.displayName)
        let speech = SettingsValues.speechName(provider: saved?.provider, model: saved?.model)
        writeUpValue = SettingsValues.writeUpValue(chosen: processOn.chosen, deviceWord: SettingsCopy.deviceWord)
        let root = URL(fileURLWithPath: handle.modelsDirectory())
        let bytes = await Task.detached { ModelsDisk.bytes(in: root) }.value
        storageValue = SettingsValues.storageValue(bytes: bytes)
        modelsValue = SettingsValues.modelsValue(speech: speech, writer: writer, cloudOnly: processOn.chosen == "cloud_only", bytes: bytes)
        remindersValue = SettingsValues.remindersValue(handle.notificationPrefs().reminder)
        let voices = (try? await handle.settingsVoices()) ?? []
        speakersValue = SettingsValues.speakersValue(named: voices.filter { $0.named && $0.id != "speaker-me" }.count)
        diagnosticsValue = SettingsValues.diagnosticsValue(entries: Int(diagLineCount()))
    }
}

// MARK: Theme
/// System / Dark / Light, saved by the core (`theme`). Applied to every window, so the dynamic colours of `Theme`
/// follow it. Call `SettingsTheme.applySaved()` at launch (the app root); Settings applies it on change.
@MainActor
enum SettingsTheme {
    static func apply(_ preference: String) {
        // The app's own mirror (preferredColorScheme), so the two cannot disagree.
        ThemeSettings.shared.adopt(preference)
        let style: UIUserInterfaceStyle = preference == "light" ? .light : preference == "dark" ? .dark : .unspecified
        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            for window in windowScene.windows { window.overrideUserInterfaceStyle = style }
        }
    }

    static func applySaved() async {
        if let core = try? await SettingsModel.shared.core() { apply(core.themePreference()) }
    }
}

// MARK: Device facts
enum SettingsDevice {
    /// The hardware identifier ("iPhone15,2").
    static var hardwareIdentifier: String {
        var system = utsname()
        uname(&system)
        return withUnsafePointer(to: &system.machine) {
            $0.withMemoryRebound(to: CChar.self, capacity: Int(_SYS_NAMELEN)) { String(cString: $0) }
        }
    }

    /// What the device can say about where the data lives (the processing record's `HostFacts`).
    static func facts() -> SettingsHostFacts {
        let root = SettingsModel.databaseURL.deletingLastPathComponent()
        return SettingsHostFacts(
            device: hardwareIdentifier,
            deviceKind: SettingsCopy.deviceName,
            passcodeSet: DataProtection.passcodeSet(),
            dataProtectionVerified: DataProtection.protect(root: root)
        )
    }

    static var versionLine: String {
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
        return ["Skjald", version, UIDevice.current.userInterfaceIdiom == .pad ? "iPadOS" : "iOS", "on-device build"]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

// MARK: Data protection (data_protection.rs)
/// iOS Data Protection for what Skjald stores. The class is `completeUntilFirstUserAuthentication` (not
/// `complete`: a recording has to keep writing with the screen locked). Applied explicitly to what is already
/// there and read back, so "encrypted at rest" is claimed from a check rather than an assumption. Models are skipped.
enum DataProtection {
    static let skipDirectories: Set<String> = ["models"]

    /// `total > 0 && failed == 0 && mismatched == 0`.
    static func verified(total: Int, failed: Int, mismatched: Int) -> Bool { total > 0 && failed == 0 && mismatched == 0 }

    /// Whether a passcode is set: `canEvaluatePolicy(.deviceOwnerAuthentication)` is true when one is (Face ID cannot be
    /// enrolled without one) and fails with `.passcodeNotSet` when none is. Anything else is unknown (nil).
    static func passcodeSet() -> Bool? {
        let context = LAContext()
        var error: NSError?
        if context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) { return true }
        if let error, error.code == LAError.passcodeNotSet.rawValue { return false }
        return nil
    }

    /// Applies the class under `root` and reads it back: `true` only when every item carries it.
    static func protect(root: URL) -> Bool? {
        let fm = FileManager.default
        guard fm.fileExists(atPath: root.path) else { return nil }
        let wanted = FileProtectionType.completeUntilFirstUserAuthentication
        var total = 0, failed = 0, mismatched = 0
        var items: [URL] = [root]
        if let walker = fm.enumerator(at: root, includingPropertiesForKeys: [.isDirectoryKey], options: []) {
            for case let url as URL in walker {
                let isDirectory = (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
                if isDirectory && skipDirectories.contains(url.lastPathComponent) { walker.skipDescendants(); continue }
                items.append(url)
            }
        }
        for url in items {
            total += 1
            let current = (try? fm.attributesOfItem(atPath: url.path))?[.protectionKey] as? FileProtectionType
            if current != wanted {
                do { try fm.setAttributes([.protectionKey: wanted], ofItemAtPath: url.path) } catch { failed += 1; continue }
                let after = (try? fm.attributesOfItem(atPath: url.path))?[.protectionKey] as? FileProtectionType
                if after != wanted { mismatched += 1 }
            }
        }
        return verified(total: total, failed: failed, mismatched: mismatched)
    }
}

// MARK: Notification permission
enum SettingsNotificationPermission {
    /// True only when the person refused: "prompt" (not asked yet) is not a refusal.
    static func denied() async -> Bool {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        return settings.authorizationStatus == .denied
    }
}

// MARK: Models on disk
/// How much room the downloaded models take, for the Settings list and the Models page's storage bar.
enum ModelsDisk {
    /// Bytes under `directory`, all files.
    static func bytes(in directory: URL) -> UInt64 {
        guard let walker = FileManager.default.enumerator(
            at: directory, includingPropertiesForKeys: [.totalFileAllocatedSizeKey, .isRegularFileKey]) else { return 0 }
        var total: UInt64 = 0
        for case let url as URL in walker {
            let values = try? url.resourceValues(forKeys: [.totalFileAllocatedSizeKey, .isRegularFileKey])
            if values?.isRegularFile == true { total += UInt64(values?.totalFileAllocatedSize ?? 0) }
        }
        return total
    }

    /// The speech models (everything but `summary`) and the Writer (`summary`), in bytes.
    static func split(modelsDirectory: URL) -> (transcriber: UInt64, writer: UInt64) {
        let writer = bytes(in: modelsDirectory.appendingPathComponent("summary", isDirectory: true))
        let all = bytes(in: modelsDirectory)
        return (all >= writer ? all - writer : 0, writer)
    }

    /// Free bytes the system would give an app for something important.
    static func freeBytes(near url: URL) -> UInt64 {
        let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return UInt64(max(0, values?.volumeAvailableCapacityForImportantUsage ?? 0))
    }
}

extension SettingsModel {
    /// "21 meetings, all stored on this phone" (the header's mono line), once the count is known.
    var meetingsLine: String? {
        guard let n = meetingCount else { return nil }
        return "\(n) \(n == 1 ? "meeting" : "meetings") \u{00B7} stored on this \(SettingsCopy.deviceWord)"
    }

    /// "Free · 12 meetings" without the meeting count until it is known (the header's mono line).
    func planLine(plan: String) -> String {
        guard let n = meetingCount else { return plan }
        return "\(plan) \u{00B7} \(n) \(n == 1 ? "meeting" : "meetings")"
    }

    /// The grey value of a list row, the same on the phone's sheet and the iPad's pane.
    func value(for key: SettingsPageKey, plan: PlanState, watch: WatchRules.Status) -> String {
        switch key {
        case .models: return modelsValue
        case .processOn: return writeUpValue
        case .storage: return storageValue
        case .general: return ""
        case .appearance: return SettingsCopy.themeValue(themePreference)
        case .about: return Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
        case .calendar: return SettingsValues.calendarAndReminders(calendar: calendarValue, reminders: remindersValue)
        case .notifications: return ""
        case .destinations: return destinationsValue
        case .cloud: return account?.listValue(storeKitPlan: plan.name) ?? ""
        case .privacy: return privacyValue
        case .speakers: return speakersValue
        case .diagnostics: return diagnosticsValue
        case .appleWatch: return WatchRules.statusValue(watch)
        default: return ""
        }
    }
}

/// What the Settings list needs to know about the account: whether this phone is signed in, as whom, and the plan.
struct AccountSummary: Equatable {
    let signedIn: Bool
    let email: String?
    let tierName: String?
    /// A beta key is connected: there is no account behind it.
    let betaKey: Bool

    init(_ status: CloudAccountStatus) {
        signedIn = status.signedIn
        email = status.email
        tierName = status.tierName
        betaKey = status.tokenKind == "static"
    }

    /// The plan: the service's tier, else the StoreKit plan, else "No plan".
    func planName(storeKitPlan: String) -> String {
        if betaKey { return "Beta key" }
        if let tierName { return tierName }
        return storeKitPlan == "Free" ? "No plan" : storeKitPlan
    }

    /// The grey value of the Account row in the iPad's list.
    func listValue(storeKitPlan: String) -> String {
        guard signedIn else { return "Sign in" }
        return planName(storeKitPlan: storeKitPlan)
    }

    /// The first line of the card: the address, or "Signed in" for a hidden Apple address or a beta key.
    var title: String {
        guard let email, !email.isEmpty else { return betaKey ? "Connected with a beta key" : "Signed in" }
        return email.lowercased().hasSuffix("privaterelay.appleid.com") ? "Signed in with Apple" : email
    }
}
