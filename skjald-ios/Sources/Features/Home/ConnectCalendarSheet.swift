import SwiftUI

/// "Connect calendar" (design handoff v2, 2c): one sheet for Apple Calendar, Google and Outlook, opened from
/// Home's calendar card. Google and Outlook are the rows and sign-in of Settings > Meetings. Reminders are asked
/// right after a calendar connects, never before.
struct ConnectCalendarSheet: View {
    @EnvironmentObject private var home: HomeModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var accounts = CalendarAccounts.shared
    @StateObject private var providers = CalendarProvidersModel()
    @State private var appleWorking = false
    @State private var askedReminders = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Connect calendar")
                    .font(Theme.body(22, weight: .bold)).tracking(-0.5).foregroundStyle(Theme.foreground)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                Button("Done") { dismiss() }
                    .font(Theme.body(16, weight: .semibold)).foregroundStyle(Theme.cyan)
                    .frame(minWidth: 44, minHeight: 44)
            }
            Text("Skjald shows today\u{2019}s meetings and reminds you before they start. Events stay on the \(deviceWordNow()).")
                .font(Theme.serif(16)).lineSpacing(16 * 0.3).foregroundStyle(Theme.muted)
                .padding(.top, 6).padding(.bottom, 18)
            SettingsCard(bottom: 8) {
                ButtonRow(title: "Apple Calendar", description: "Use the calendars on this \(deviceWordNow())",
                          actionLabel: appleWorking ? "Working\u{2026}" : (home.calendarConnected == true && AppleCalendarPreferences.enabled ? "Connected" : "Connect"),
                          disabled: appleWorking) { Task { await connectApple() } }
                if SettingsFlags.googleOutlookCalendars {
                    CalendarProviderRow(provider: .google, model: providers)
                    CalendarProviderRow(provider: .microsoft, model: providers)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 28).padding(.top, 20)
        .background(Theme.background.ignoresSafeArea())
        .settingsToast()
        .task { await providers.load() }
        // A Google or Outlook account connected here.
        .onChange(of: accounts.connectedShortNames) { names in
            if !names.isEmpty { Task { await connected() } }
        }
        .presentationDetents([.medium, .large])
    }

    private func connectApple() async {
        appleWorking = true
        defer { appleWorking = false }
        if await home.turnOnAppleCalendar() { await connected() }
    }

    /// A calendar is connected: refresh Home, then ask for reminders (once per sheet).
    private func connected() async {
        home.refreshCalendar()
        guard !askedReminders else { return }
        askedReminders = true
        _ = await OnboardingPermissions.requestNotifications()
        NotificationCenter.default.post(name: .skjaldRemindersChanged, object: nil)
    }
}
