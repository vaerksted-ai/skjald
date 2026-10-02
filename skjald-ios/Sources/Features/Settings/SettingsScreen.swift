import SwiftUI

/// Whether the Skjald Cloud row, page and paywall exist. Off, as in the web app (`ENABLE_SKJALD_CLOUD`): there is
/// no backend (accounts, metering, sync, cloud model) behind them. Compile-time, so nothing of it ships while off.
enum SettingsFlags {
    /// ON for internal testing: the Skjald Cloud row opens a page to point the app at a service with a beta key
    /// and choose Device or Cloud (Features/Cloud/CloudPage.swift). Plans, purchases and Sign in with Apple are not
    /// built, so this is not a release switch.
    static let skjaldCloud = true
    /// The erasure request and the processing record (`ENABLE_PRIVACY_TOOLS`).
    static let privacyTools = true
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
    case appleWatch

    var title: String {
        switch self {
        case .general: return "General"
        case .calendar: return "Meetings"
        case .notifications: return "Notifications"
        case .destinations: return "Send to"
        case .cloud: return "Skjald Cloud"
        case .privacy: return "Privacy"
        case .models: return "Models"
        case .language: return "Language"
        case .processOn: return "Process on"
        case .erase: return "Remove a person"
        case .record: return "Processing record"
        case .appleWatch: return "Apple Watch"
        }
    }
}

// MARK: Root
/// Settings on iPhone (design handoff v5, "More screens"): a glass sheet with the rows of the list (General, Meetings,
/// Notifications under Recording; Send to under Connections; Privacy under Data), and the footer. A row opens its
/// page full screen with a glass back button. Draws its own header, so the system bar is hidden.
struct SettingsScreen: View {
    @EnvironmentObject private var router: AppRouter
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var model = SettingsModel.shared
    @ObservedObject private var watchState = WatchState.shared
    @State private var drag: CGFloat = 0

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
                                    ValueRow(title: row.title, value: value(for: row.key)) {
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
        HStack(spacing: 14) {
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
            Spacer(minLength: 0)
            if SettingsFlags.skjaldCloud {
                Button { router.push(.settingsPage(SettingsPageKey.cloud.rawValue)) } label: {
                    Text("Upgrade").font(Theme.body(14, weight: .semibold)).foregroundStyle(Color.white)
                        .padding(.horizontal, 16).frame(minHeight: 44)
                        .background(Capsule().fill(Theme.sunset))
                }
                .settingsPress()
            }
        }
    }

    /// "Free · 12 meetings"; just the plan until the count is known.
    private var planLine: String {
        guard let n = model.meetingCount else { return "Free" }
        return "Free · \(n) \(n == 1 ? "meeting" : "meetings")"
    }

    // MARK: Rows
    private struct RowDef { let key: SettingsPageKey; let title: String }
    private struct SectionDef { let title: String; let rows: [RowDef] }

    /// The rows of the list in order (model.ts `GROUPS`). Skjald Cloud only behind its flag; Models only where a
    /// Models page was provided; the Mac's "Developer" row does not exist on a phone.
    private var sections: [SectionDef] {
        var out: [SectionDef] = [
            SectionDef(title: SettingsCopy.sectionRecording, rows: [
                RowDef(key: .general, title: "General"),
                RowDef(key: .calendar, title: "Meetings"),
                RowDef(key: .notifications, title: "Notifications"),
            ]),
        ]
        var connections = [RowDef(key: .destinations, title: "Send to")]
        if SettingsFlags.skjaldCloud { connections.append(RowDef(key: .cloud, title: "Skjald Cloud")) }
        out.append(SectionDef(title: SettingsCopy.sectionConnections, rows: connections))
        out.append(SectionDef(title: SettingsCopy.sectionData, rows: [RowDef(key: .privacy, title: "Privacy")]))
        var devices: [RowDef] = []
        if SettingsHooks.modelsPage != nil { devices.append(RowDef(key: .models, title: "Models")) }
        // Shown only while a watch is paired (watch workstream; Features/Watch).
        if watchState.status.visible { devices.append(RowDef(key: .appleWatch, title: "Apple Watch")) }
        if !devices.isEmpty { out.append(SectionDef(title: SettingsCopy.sectionDevices, rows: devices)) }
        return out
    }

    /// The grey value at the right of a list row.
    private func value(for key: SettingsPageKey) -> String {
        switch key {
        case .general: return SettingsCopy.themeValue(model.themePreference)
        case .calendar: return model.calendarValue
        case .destinations: return model.destinationsValue
        case .privacy: return model.privacyValue
        case .appleWatch: return WatchRules.statusValue(watchState.status)
        default: return ""
        }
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
                .foregroundStyle(Theme.foreground).lineLimit(1)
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
        case .models:
            if let models = SettingsHooks.modelsPage { models() }
        case .appleWatch: AppleWatchPage()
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

// MARK: Paywall
/// Plan / Skjald Cloud paywall (behind the same flag as the web app: off). The plan and purchase card's offer state
/// (price, the four points, Subscribe, Apple's billing note and disclosure, Restore, Team and Enterprise). UI only: there
/// is no Cloud backend and no StoreKit client in this app, so Subscribe does nothing and says so.
struct PaywallScreen: View {
    @Environment(\.dismiss) private var dismiss
    @State private var notice: String?

    var body: some View {
        ZStack {
            Theme.scrim.ignoresSafeArea().onTapGesture { dismiss() }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(SettingsCopy.planCardEyebrow.uppercased())
                        .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(SettingsCopy.cardPrice(nil))
                            .font(Theme.body(44, weight: .bold)).tracking(-1.76).foregroundStyle(Theme.foreground)
                        Text("a month").font(Theme.body(14)).foregroundStyle(Theme.muted)
                    }
                    .padding(.top, 16)
                    VStack(alignment: .leading, spacing: 0) {
                        SettingsRule()
                        ForEach(Array(SettingsCopy.planCardPoints.enumerated()), id: \.offset) { index, point in
                            if index > 0 { SettingsRule() }
                            Text(point).font(Theme.body(15)).foregroundStyle(Theme.foreground)
                                .padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .padding(.top, 22)
                    Text(SettingsCopy.cloudNotAvailableNote)
                        .font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.pink).padding(.top, 8)
                    Button { notice = SettingsCopy.cloudNotAvailableNote } label: {
                        Text(SettingsCopy.subscribeLabel(nil))
                            .font(Theme.body(16, weight: .bold)).foregroundStyle(Color.white)
                            .frame(maxWidth: .infinity).frame(height: 54)
                            .background(Capsule().fill(Theme.sunset))
                    }
                    .settingsPress().padding(.top, 22)
                    Text(SettingsCopy.planBillingNote)
                        .font(Theme.body(12.5)).lineSpacing(3.5).foregroundStyle(Theme.muted).padding(.top, 16)
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(SettingsCopy.subscriptionDisclosure(price: nil), id: \.self) { line in
                            Text(line).font(Theme.body(12)).lineSpacing(3).foregroundStyle(Theme.dim)
                        }
                        HStack(spacing: 16) {
                            Text(SettingsCopy.termsLabel).underline()
                            Text(SettingsCopy.privacyLabel).underline()
                        }
                        .font(Theme.body(13)).foregroundStyle(Theme.cyan)
                    }
                    .padding(.top, 8)
                    HStack {
                        Text("Restore purchases")
                        Spacer()
                        Text(SettingsCopy.planTeamLabel)
                    }
                    .font(Theme.body(13)).foregroundStyle(Theme.cyan).frame(minHeight: 44)
                    if let notice {
                        Text(notice).font(Theme.body(13)).foregroundStyle(Theme.foreground).padding(.top, 8)
                    }
                    Button { dismiss() } label: {
                        Text("Not now").font(Theme.body(13)).foregroundStyle(Theme.dim)
                            .frame(maxWidth: .infinity).frame(minHeight: 44)
                    }
                }
                .padding(28)
                .frame(maxWidth: 400)
                .settingsGlass(RoundedRectangle(cornerRadius: 28, style: .continuous), fill: Theme.glassSheet)
                .padding(12)
                .frame(maxWidth: .infinity)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .presentationBackground(.clear)
    }
}

/// A sheet's shape: rounded at the top corners only (the web's `rounded-t-sheet`).
struct TopRoundedShape: Shape {
    var radius: CGFloat
    func path(in rect: CGRect) -> Path {
        Path(UIBezierPath(roundedRect: rect, byRoundingCorners: [.topLeft, .topRight],
                          cornerRadii: CGSize(width: radius, height: radius)).cgPath)
    }
}
