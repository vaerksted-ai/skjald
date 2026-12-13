import SwiftUI

/// Whether the Skjald Cloud row, page and paywall exist (the web app's `ENABLE_SKJALD_CLOUD`). Compile-time, so
/// nothing of it ships while off.
enum SettingsFlags {
    /// On: the Skjald Cloud row opens the page to sign in with Apple (or, in Debug builds, point the app at a
    /// service with a beta key) and choose Device or Cloud (Features/Cloud/CloudPage.swift). The paywall buys a
    /// paid plan through StoreKit 2 (Features/Plans); there is no trial.
    static let skjaldCloud = true
    /// "Your own server" on the Account page: a service address and an app key, so a customer's IT can run the Cloud
    /// service (`cloud/`) on its own infrastructure. **Off**: nothing of it shows in a release build and the app talks
    /// to the address it was built with (Værksted Cloud). Debug builds show the same rows regardless. Turn on for the
    /// build that ships it, after the deploy guide exists.
    static let ownServer = false
    /// The erasure request and the processing record (`ENABLE_PRIVACY_TOOLS`).
    static let privacyTools = true
    /// Sync across devices (T-28): the Sync block on the Cloud page, the FROM and SYNCED tags, Home's quiet line, the
    /// key store and the background task. **Off, none of it exists**: no row, screen, tag or background work, and the
    /// core is never asked about sync. The owner turns it on after counsel has signed off the privacy wording.
    static let sync = false
    /// The Google and Outlook connect rows (Settings > Meetings and Home's Connect calendar sheet). **Off for the first
    /// App Store build**: Google's consent screen is in Testing (only 2 test users can connect, and the calendar scope
    /// needs Google's verification) and no Microsoft app registration exists yet, so the rows would fail for Apple's
    /// reviewers and every customer. Apple Calendar is unaffected. Turn on once Google is verified and the Microsoft
    /// registration (redirect `skjald://oauth/microsoft`) exists, with both client IDs in the build.
    static let googleOutlookCalendars = false
    /// The "past meetings" options of sync (last 30 days, everything) and the Wi-Fi switch for them. **Off, a meeting
    /// recorded before sync was turned on never leaves the device**: the sheet says so and offers no choice, and the
    /// core refuses the wider choices even if asked (`SyncFfiError` `history_disabled`). Counsel has not approved
    /// uploading what was recorded before the person agreed; the flag stays off until they do.
    static let syncHistory = false
}

/// Integration points for pieces Settings does not own. All default to "absent".
enum SettingsHooks {
    /// The Models page (the speech and outcome model choice, the onboarding workstream's). While nil the
    /// "Models" row is not listed.
    static var modelsPage: (() -> AnyView)?
    /// Whether a recording is running ("Delete everything" refuses while one is: the web's core check).
    static var isRecording: () -> Bool = { false }
    /// Rewrites an outcome after an erasure blanked it (the intelligence workstream's `write_outcome`). Throws if it
    /// could not; the default does nothing, so the outcome stays blank and the receipt says so.
    static var writeOutcome: (_ meetingId: String) async throws -> Void = { _ in throw SettingsHookError.notWired }
}

enum SettingsHookError: Error { case notWired }

/// The pages of Settings, by the key `Route.settingsPage(String)` carries (model.ts `SettingsKey`).
enum SettingsPageKey: String {
    case general, calendar, notifications, destinations, cloud, signIn, privacy, models, appearance, about
    case language, processOn, erase, record
    case speakers, diagnostics
    case appleWatch
    /// Sync's pages (only reachable from the Sync block, which exists only while `SettingsFlags.sync` is on).
    case syncExplainer, syncDevices, syncRecovery
    /// Opens the Models page, which carries the storage bar; its own key so the iPad pane can select it.
    case storage

    var title: String {
        switch self {
        case .general: return "Recording"
        case .calendar: return "Calendar & reminders"
        case .notifications: return "Calendar & reminders"
        case .destinations: return "Send to"
        case .cloud: return "Account"
        case .signIn: return "Sign in"
        case .privacy: return "Privacy"
        case .models: return "Models"
        case .language: return "Language"
        case .processOn: return "Where meetings are processed"
        case .erase: return "Remove a person"
        case .record: return "Processing record"
        case .speakers: return "Voices"
        case .appearance: return "Appearance"
        case .about: return "About"
        case .diagnostics: return "Diagnostics"
        case .appleWatch: return "Apple Watch"
        case .syncExplainer: return "What syncs"
        case .syncDevices: return "Devices"
        case .syncRecovery: return "Recovery code"
        case .storage: return "Storage"
        }
    }
}

// MARK: Root
/// Settings on iPhone: a full page with a glass back button, the Account card, then the rows (Processing; Recording;
/// Connections; Data) and the footer. A row opens its page full screen with the same back button. Draws its own header,
/// so the system bar is hidden.
struct SettingsScreen: View {
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var watchState = WatchState.shared
    @ObservedObject private var plans = PlanModel.shared

    /// A full page, like every Settings page under it: the glass back button and the title, then the list. (It used to be
    /// a bottom sheet with a drag handle; a sheet has no visible way out.)
    var body: some View {
        VStack(spacing: 0) {
            topBar
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    subtitle.padding(.bottom, 20)
                    AccountCard().padding(.bottom, 8)
                    ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                        VStack(alignment: .leading, spacing: 0) {
                            SettingsEyebrow(text: section.title, color: Theme.dim)
                            SettingsCard {
                                ForEach(section.rows, id: \.key) { row in
                                    ValueRow(title: row.title, value: model.value(for: row.key, plan: plans.plan, watch: watchState.status)) {
                                        router.push(.settingsPage(row.key.rawValue))
                                    }
                                }
                            }
                        }
                    }
                    footer
                }
                .padding(.horizontal, 28)
                .padding(.top, 4)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.hidden)
        }
        .background(Theme.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .background(SwipeBackEnabler())
        .denseTypeSize()
        .settingsToast()
        .task { await model.loadSummary() }
        .onAppear { SettingsTheme.apply(model.themePreference) }
    }

    private var topBar: some View {
        HStack(spacing: 12) {
            Button { dismiss() } label: {
                Image(systemName: "chevron.left")
                    .font(.system(size: 19, weight: .semibold)).foregroundStyle(Theme.cyan)
                    .frame(width: 44, height: 44)
                    .settingsGlass(Circle())
            }
            .settingsPress()
            .accessibilityLabel("Back")
            Text("Settings")
                .font(Theme.body(20, weight: .bold)).tracking(-0.5)
                .foregroundStyle(Theme.foreground)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 14)
    }

    // MARK: Subtitle
    /// A mono line with what is on this phone. The account and the plan live in the Account card below.
    @ViewBuilder private var subtitle: some View {
        if let line = model.meetingsLine {
            Text(line.uppercased())
                .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var sections: [SettingsSectionDef] {
        SettingsLayout.sections(watchVisible: watchState.status.visible, device: SettingsCopy.deviceWord).filter { $0.title != SettingsCopy.sectionAccount }
    }

    // MARK: Footer
    /// What this device promises, then "Skjald 0.4.2 · iOS · on-device build". The promise is shown only while the
    /// processing record says it is true; until the record is read, no promise.
    private var footer: some View {
        let promise = SettingsCopy.settingsPromiseLine(model.record)
        return VStack(alignment: .leading, spacing: 0) {
            if let promise {
                Text(promise).font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(SettingsDevice.versionLine.uppercased())
                .font(Theme.mono(12)).tracking(1.2).foregroundStyle(Theme.dim)
                .padding(.top, promise == nil ? 0 : 12)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 16)
        .overlay(alignment: .top) { SettingsRule() }
        .padding(.bottom, 44)
    }
}

// MARK: Layout
struct SettingsRowDef { let key: SettingsPageKey; let title: String }
struct SettingsSectionDef { let title: String; let rows: [SettingsRowDef] }

/// The rows of the list in order, one definition for the phone's sheet and the iPad's pane (model.ts `GROUPS`):
/// THIS PHONE first, then Recording, Connections, Data and, with a watch paired, Devices. Skjald Cloud only behind its
/// flag; the Mac's "Developer" row does not exist on a phone.
enum SettingsLayout {
    static func sections(watchVisible: Bool, device: String) -> [SettingsSectionDef] {
        var out: [SettingsSectionDef] = []
        // One account row. The phone draws it as `AccountCard` instead (a card with the sign-in buttons); the iPad's
        // pane lists it like any other row.
        if SettingsFlags.skjaldCloud {
            out.append(SettingsSectionDef(title: SettingsCopy.sectionAccount, rows: [SettingsRowDef(key: .cloud, title: "Account")]))
        }
        out.append(SettingsSectionDef(title: SettingsCopy.sectionProcessing, rows: [
            SettingsRowDef(key: .processOn, title: "Process meetings"),
            SettingsRowDef(key: .models, title: "Models on this \(device)"),
        ]))
        out.append(SettingsSectionDef(title: SettingsCopy.sectionMeetings, rows: [
            SettingsRowDef(key: .general, title: "Recording"),
            SettingsRowDef(key: .calendar, title: "Calendar & reminders"),
            SettingsRowDef(key: .destinations, title: "Send to"),
        ]))
        out.append(SettingsSectionDef(title: SettingsCopy.sectionPrivacy, rows: [
            SettingsRowDef(key: .privacy, title: "Privacy"),
            SettingsRowDef(key: .speakers, title: "Voices"),
        ]))
        out.append(SettingsSectionDef(title: SettingsCopy.sectionApp, rows: [
            SettingsRowDef(key: .appearance, title: "Appearance"),
            SettingsRowDef(key: .diagnostics, title: "Diagnostics"),
            SettingsRowDef(key: .about, title: "About"),
        ]))
        // Shown only while a watch is paired (watch workstream; Features/Watch).
        if watchVisible {
            out.append(SettingsSectionDef(title: SettingsCopy.sectionDevices, rows: [SettingsRowDef(key: .appleWatch, title: "Apple Watch")]))
        }
        return out
    }
}

// MARK: Page shell
/// One Settings page: the glass back button and the title over the page's content. The same model and pages on every
/// device; this draws the header and the way back.
struct SettingsPageScreen: View {
    let page: String
    @Environment(\.dismiss) private var dismiss
    @Environment(\.deskLayout) private var deskLayout

    var body: some View {
        let key = SettingsPageKey(rawValue: page)
        VStack(spacing: 0) {
            header(title: key?.title ?? page.capitalized)
            ScrollView {
                content(key)
                    .padding(.horizontal, 28)
                    .padding(.top, 12)
                    .padding(.bottom, 60)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Theme.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .background(SwipeBackEnabler())
        .denseTypeSize()
        .settingsToast()
    }

    private func header(title: String) -> some View {
        HStack(spacing: 12) {
            if !deskLayout {
                Button { dismiss() } label: {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 19, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .frame(width: 44, height: 44)
                        .settingsGlass(Circle())
                }
                .settingsPress()
                .accessibilityLabel("Back")
            }
            Text(title)
                .font(Theme.body(20, weight: .bold)).tracking(-0.5)
                .foregroundStyle(Theme.foreground).lineLimit(2).minimumScaleFactor(0.8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 18)
        .background(LinearGradient(colors: [Theme.backgroundFade, Theme.backgroundFade.opacity(0)],
                                   startPoint: .init(x: 0.5, y: 0.4), endPoint: .bottom))
    }

    @ViewBuilder
    private func content(_ key: SettingsPageKey?) -> some View {
        switch key {
        case .general: GeneralPage()
        case .language: LanguagePage()
        case .calendar, .notifications: CalendarAndRemindersPage()
        case .appearance: AppearancePage()
        case .about: AboutPage()
        case .destinations: DestinationsPage()
        case .privacy: PrivacyPage()
        case .erase: ErasePage()
        case .record: ProcessingRecordPage()
        case .speakers: SpeakersPage()
        case .diagnostics: DiagnosticsPage()
        case .models, .storage:
            if let models = SettingsHooks.modelsPage { models() } else { ModelsPage() }
        case .appleWatch: AppleWatchPage()
        case .syncExplainer: SyncExplainerPage()
        case .syncDevices: SyncDevicesPage()
        case .syncRecovery: SyncRecoveryPage()
        case .cloud: CloudPage(section: .account)
        case .processOn: CloudPage(section: .processing)
        case .signIn: AccountSignInPage()
        case .none:
            EmptyView()
        }
    }
}

// MARK: Toast
/// A short message at the bottom (the web's sonner toast).
struct SettingsToast: ViewModifier {
    @ObservedObject private var model = SettingsModel.shared

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            if let message = model.toast {
                Text(message)
                    .font(Theme.body(14)).foregroundStyle(Theme.foreground)
                    .multilineTextAlignment(.leading)
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .settingsGlass(RoundedRectangle(cornerRadius: 16, style: .continuous), fill: Theme.glassSheet)
                    .padding(.horizontal, 16).padding(.bottom, 24)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .onTapGesture { model.toast = nil }
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
        .animation(.easeOut(duration: 0.2), value: model.toast)
    }
}

extension View {
    func settingsToast() -> some View { modifier(SettingsToast()) }
}

/// A sheet's shape: rounded at the top corners only (the web's `rounded-t-sheet`).
struct TopRoundedShape: Shape {
    var radius: CGFloat
    func path(in rect: CGRect) -> Path {
        Path(UIBezierPath(roundedRect: rect, byRoundingCorners: [.topLeft, .topRight],
                          cornerRadii: CGSize(width: radius, height: radius)).cgPath)
    }
}
