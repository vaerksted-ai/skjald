import SwiftUI

/// Whether the Skjald Cloud row, page and paywall exist (the web app's `ENABLE_SKJALD_CLOUD`). Compile-time, so
/// nothing of it ships while off.
enum SettingsFlags {
    /// On: the Skjald Cloud row opens the page to sign in with Apple (or, in Debug builds, point the app at a
    /// service with a beta key) and choose Device or Cloud (Features/Cloud/CloudPage.swift). The paywall buys a
    /// paid plan through StoreKit 2 (Features/Plans); there is no trial.
    static let skjaldCloud = true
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
    case general, calendar, notifications, destinations, cloud, privacy, models
    case language, processOn, erase, record
    case speakers, diagnostics
    case appleWatch
    /// Sync's pages (only reachable from the Sync block, which exists only while `SettingsFlags.sync` is on).
    case syncExplainer, syncDevices, syncRecovery
    /// Opens the Models page, which carries the storage bar; its own key so the iPad pane can select it.
    case storage

    var title: String {
        switch self {
        case .general: return "General"
        case .calendar: return "Calendar"
        case .notifications: return "Reminders"
        case .destinations: return "Send to"
        case .cloud: return "Skjald Cloud"
        case .privacy: return "Privacy"
        case .models: return "Models"
        case .language: return "Language"
        case .processOn: return "Write up on"
        case .erase: return "Remove a person"
        case .record: return "Processing record"
        case .speakers: return "Speakers"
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
/// Settings on iPhone (design handoff v5, "More screens"): a glass sheet with the rows of the list (Models, Write up on and
/// Storage under This phone; General, Calendar and Reminders under Recording; Send to and Skjald Cloud under
/// Connections; Privacy, Speakers and Diagnostics under Data), and the footer. A row opens its
/// page full screen with a glass back button. Draws its own header, so the system bar is hidden.
struct SettingsScreen: View {
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var watchState = WatchState.shared
    @ObservedObject private var plans = PlanModel.shared
    @State private var drag: CGFloat = 0
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        ZStack(alignment: .bottom) {
            Theme.page.ignoresSafeArea()
            Color.clear.contentShape(Rectangle()).ignoresSafeArea().onTapGesture { dismiss() }
                .accessibilityLabel("Dismiss").accessibilityAddTraits(.isButton)
            sheet
                .offset(y: max(0, drag))
                .gesture(
                    DragGesture()
                        .onChanged { drag = $0.translation.height }
                        .onEnded { value in
                            if value.translation.height > 80 { dismiss() }
                            withAnimation(.spring(response: 0.3, dampingFraction: 0.85)) { drag = 0 }
                        }
                )
        }
        .toolbar(.hidden, for: .navigationBar)
        .denseTypeSize()
        .settingsToast()
        .task { await model.loadSummary() }
        .onAppear { SettingsTheme.apply(model.themePreference) }
    }

    private var sheet: some View {
        VStack(spacing: 0) {
            Capsule().fill(Theme.foreground.opacity(0.25)).frame(width: 38, height: 5).padding(.bottom, 24)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header.padding(.bottom, 20)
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
            }
            .scrollIndicators(.hidden)
        }
        .padding(.horizontal, 28)
        .padding(.top, 14)
        .frame(maxWidth: .infinity)
        .frame(maxHeight: UIScreen.main.bounds.height - 96)
        .background {
            TopRoundedShape(radius: Theme.Radius.sheet)
                .fill(Theme.glassSheet)
                .background(.thinMaterial, in: TopRoundedShape(radius: Theme.Radius.sheet))
                .ignoresSafeArea(edges: .bottom)
        }
    }

    // MARK: Header
    /// An avatar circle, the title and a mono plan line, "Free · 12 meetings". There is no account, so the circle is the
    /// app's own initial and the count is this device's.
    private var header: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12))
            : AnyLayout(HStackLayout(spacing: 14))
        return layout {
            Text("S")
                .font(Theme.body(18, weight: .bold)).foregroundStyle(Color.white)
                .frame(width: 44, height: 44)
                .background(Circle().fill(Theme.sunset))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 5) {
                Text("Settings")
                    .font(Theme.body(22, weight: .bold)).tracking(-0.44)
                    .foregroundStyle(Theme.foreground)
                    .accessibilityAddTraits(.isHeader)
                Text(planLine.uppercased())
                    .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
            }
            if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
            SeePlansPill()
        }
    }

    private var planLine: String { model.planLine(plan: plans.plan.name) }

    private var sections: [SettingsSectionDef] {
        SettingsLayout.sections(watchVisible: watchState.status.visible, device: SettingsCopy.deviceWord)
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
        var out: [SettingsSectionDef] = [
            SettingsSectionDef(title: "This \(device)", rows: [
                SettingsRowDef(key: .models, title: "Models"),
                SettingsRowDef(key: .processOn, title: "Write up on"),
                SettingsRowDef(key: .storage, title: "Storage"),
            ]),
            SettingsSectionDef(title: SettingsCopy.sectionRecording, rows: [
                SettingsRowDef(key: .general, title: "General"),
                SettingsRowDef(key: .calendar, title: "Calendar"),
                SettingsRowDef(key: .notifications, title: "Reminders"),
            ]),
        ]
        var connections = [SettingsRowDef(key: .destinations, title: "Send to")]
        if SettingsFlags.skjaldCloud { connections.append(SettingsRowDef(key: .cloud, title: "Skjald Cloud")) }
        out.append(SettingsSectionDef(title: SettingsCopy.sectionConnections, rows: connections))
        out.append(SettingsSectionDef(title: SettingsCopy.sectionData, rows: [
            SettingsRowDef(key: .privacy, title: "Privacy"),
            SettingsRowDef(key: .speakers, title: "Speakers"),
            SettingsRowDef(key: .diagnostics, title: "Diagnostics"),
        ]))
        // Shown only while a watch is paired (watch workstream; Features/Watch).
        if watchVisible {
            out.append(SettingsSectionDef(title: SettingsCopy.sectionDevices, rows: [SettingsRowDef(key: .appleWatch, title: "Apple Watch")]))
        }
        return out
    }
}

/// "See plans": the sunset pill in the header of Settings (phone sheet and iPad pane). Opens the plan sheet.
struct SeePlansPill: View {
    @EnvironmentObject private var router: AppRouter

    var body: some View {
        if SettingsFlags.skjaldCloud {
            Button { router.presentedSheet = .paywall } label: {
                Text("See plans").font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.onSunset)
                    .padding(.horizontal, 16).frame(minHeight: 44)
                    .background(Capsule().fill(Theme.sunset))
            }
            .settingsPress()
            .accessibilityLabel("See plans")
            .accessibilityHint("Opens the Skjald Cloud plans")
        }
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
        case .calendar: MeetingsPage()
        case .notifications: NotificationsPage()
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
        case .cloud, .processOn:
            CloudPage()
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
