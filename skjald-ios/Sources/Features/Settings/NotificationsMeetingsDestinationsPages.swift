import SwiftUI
import UIKit

// Settings > Notifications, Meetings (the calendar page) and Send to.
// Web: GeneralPage.tsx `NotificationCards`, components/CalendarSettings.tsx, DestinationsPage.tsx, NewWebhookDialog.tsx.

// MARK: Notifications
/// "Meeting reminders" is Off / 5 / 10 / 15 minutes before a calendar meeting; the rest are the core's own preferences,
/// which the notification code reads. Reminders that are denied by the system are said so at the top.
struct NotificationsPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @Environment(\.scenePhase) private var scenePhase
    @State private var prefs: NotificationPrefs?
    @State private var denied = false

    var body: some View {
        let off = SettingsCopy.remindersOffCopy(denied: denied)
        SettingsCard {
            if let off {
                VStack(alignment: .leading, spacing: 0) {
                    Text(off.title).rowTitleStyle(color: Theme.pink)
                    Text(off.body).rowDescriptionStyle().padding(.top, 3).fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 15)
                .accessibilityElement(children: .combine)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text("Meeting reminders").rowTitleStyle()
                Text("Before a calendar meeting, with a Record button. Detection stays on this \(SettingsCopy.deviceName).")
                    .rowDescriptionStyle().padding(.top, 3).padding(.bottom, 12)
                    .fixedSize(horizontal: false, vertical: true)
                SegmentedControl(label: "Meeting reminders", options: SettingsCopy.reminderOptions,
                                 selection: prefs?.reminder, disabled: prefs == nil) { choice in
                    update { $0.reminder = choice }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 15)
            SwitchRow(title: "Write-up is ready", description: "With Open and Send buttons.",
                      isOn: binding(\.writeUpReady, fallback: false), disabled: prefs == nil)
            SwitchRow(title: "Import finished", isOn: binding(\.importFinished, fallback: true), disabled: prefs == nil)
            SwitchRow(title: "Recording paused by a call", description: "So you can resume it.",
                      isOn: binding(\.recordingPaused, fallback: true), disabled: prefs == nil)
        }
        .task {
            if let core = try? await model.core() { prefs = core.notificationPrefs() }
            denied = await SettingsNotificationPermission.denied()
        }
        // Read again whenever the person comes back, e.g. from the system's notification settings.
        .onChange(of: scenePhase) { phase in
            if phase == .active { Task { denied = await SettingsNotificationPermission.denied() } }
        }
    }

    private func binding(_ keyPath: WritableKeyPath<NotificationPrefs, Bool>, fallback: Bool) -> Binding<Bool> {
        Binding(get: { prefs?[keyPath: keyPath] ?? fallback }, set: { value in update { $0[keyPath: keyPath] = value } })
    }

    /// Applies a change, saves it and shows what the core stored; a failure puts the page back and says so.
    private func update(_ change: (inout NotificationPrefs) -> Void) {
        guard var next = prefs else { return }
        let previous = next
        change(&next)
        prefs = next
        Task {
            do {
                prefs = try await model.core().setNotificationPrefs(prefs: next)
                // The meeting reminders are scheduled ahead: reschedule for the new lead time.
                NotificationCenter.default.post(name: .skjaldRemindersChanged, object: nil)
            }
            catch {
                prefs = previous
                model.show("Could not change the notification: \(model.message(error))")
            }
        }
    }
}

// MARK: Meetings
/// Settings > Meetings: Apple Calendar (the calendars already on the device, via EventKit) with the "Calendars to use"
/// toggles. Google and Outlook connect through the core and `ASWebAuthenticationSession` (Features/Calendars); like the
/// web, they read the account's one primary calendar, so they have no "Calendars to use" toggles.
struct MeetingsPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @Environment(\.scenePhase) private var scenePhase
    @State private var state: AppleCalendarAccess.State = .notDetermined
    @State private var enabled = true
    @State private var calendars: [AppleCalendarAccess.CalendarInfo] = []
    @State private var working = false
    @StateObject private var providers = CalendarProvidersModel()

    private var connected: Bool { state == .authorized && enabled }
    private var needsSettings: Bool { state == .denied || state == .restricted || state == .writeOnly }
    private var device: String { SettingsCopy.deviceWord }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsCard(
                title: "Calendars",
                description: "Titles and attendees inside a meeting's recorded window are read live to suggest speaker names. Nothing is stored unless you apply a suggestion."
            ) {
                ButtonRow(
                    title: "Apple Calendar",
                    description: problem ?? (connected
                        ? "On. Every calendar on this \(device), read here and nowhere else."
                        : "Uses the calendars already on this \(device). No sign-in."),
                    actionLabel: working ? "Working…" : needsSettings ? "Open Settings" : connected ? "Turn off" : (state == .notDetermined ? "Allow" : "Turn on"),
                    disabled: working
                ) { Task { await act() } }
                if SettingsFlags.googleOutlookCalendars {
                    CalendarProviderRow(provider: .google, model: providers)
                    CalendarProviderRow(provider: .microsoft, model: providers)
                }
            }
            if connected && !calendars.isEmpty { calendarsCard }
        }
        .task { await load(); await providers.load() }
        .onChange(of: scenePhase) { phase in if phase == .active { Task { await load() } } }
        .calendarDisconnectDialog(providers)
    }

    /// What to tell the person when the calendars cannot be read: the system decides, and only its settings can change it.
    private var problem: String? {
        let where_ = "Settings › Skjald › Calendars"
        switch state {
        case .denied: return "Calendar access is off. Turn it on in \(where_)."
        case .restricted: return "Calendar access is restricted on this \(device)."
        case .writeOnly: return "Skjald can add events but not read them. Allow full access in \(where_)."
        default: return nil
        }
    }

    /// Which of the device's calendars count for Home and reminders. A toggle is the person's explicit choice and always wins.
    private var calendarsCard: some View {
        SettingsCard(
            title: "Calendars to use",
            description: "Pick the calendars on this \(device) that count for Home and meeting reminders. Events marked free, all-day, cancelled or declined are always skipped."
        ) {
            ForEach(AppleCalendarAccess.group(calendars), id: \.source) { group in
                VStack(alignment: .leading, spacing: 0) {
                    SettingsEyebrow(text: group.source, color: Theme.dim).padding(.top, 12)
                    _VariadicRows {
                        ForEach(group.calendars) { calendar in
                            SwitchRow(
                                title: calendar.title,
                                description: SettingsCopy.calendarNote(calendar.kind),
                                isOn: Binding(get: { calendar.included }, set: { toggle(calendar, $0) })
                            )
                        }
                    }
                }
            }
        }
    }

    private func load() async {
        let access = AppleCalendarAccess.shared
        state = await access.status()
        guard let core = try? await model.core() else { return }
        AppleCalendarPreferences.mirror(from: core)
        enabled = core.appleCalendarEnabled()
        guard connected else { calendars = []; return }
        let overrides = Dictionary(uniqueKeysWithValues: core.appleCalendarOverrides().map { ($0.id, $0.included) })
        calendars = await access.calendars().map { calendar in
            var c = calendar
            c.included = core.calendarIncluded(kind: calendar.kind, explicit: overrides[calendar.id])
            return c
        }
    }

    private func act() async {
        working = true
        defer { working = false }
        do {
            let core = try await model.core()
            if needsSettings {
                if let url = URL(string: UIApplication.openSettingsURLString) { await UIApplication.shared.open(url) }
            } else if connected {
                try core.setAppleCalendarEnabled(enabled: false)
            } else {
                let result = try await AppleCalendarAccess.shared.request()
                if result == .authorized { try core.setAppleCalendarEnabled(enabled: true) }
            }
            await load()
        } catch {
            model.show("Could not change Apple Calendar: \(model.message(error))")
        }
    }

    private func toggle(_ calendar: AppleCalendarAccess.CalendarInfo, _ included: Bool) {
        if let index = calendars.firstIndex(where: { $0.id == calendar.id }) { calendars[index].included = included }
        Task {
            do {
                let core = try await model.core()
                try core.setAppleCalendarIncluded(id: calendar.id, included: included)
                AppleCalendarPreferences.mirror(from: core)
            }
            catch {
                model.show("Could not change that calendar: \(model.message(error))")
                await load()
            }
        }
    }
}

// MARK: Send to
/// One switch per destination, and "Add a webhook". A destination is a webhook, so a switch is the webhook's own
/// `enabled`. Audio never travels: a destination gets the outcome and, only if it was set up that way, the transcript.
struct DestinationsPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @EnvironmentObject private var router: AppRouter
    @State private var destinations: [SettingsDestination]?
    @State private var adding: String?
    @State private var connectingMaskin = false
    /// Whether the account has a Cloud plan, which webhooks and integrations need; nil until it is known.
    @State private var hasCloud: Bool?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: SettingsCopy.sendToIntro)

            if let destinations, !destinations.isEmpty {
                SettingsCard {
                    ForEach(destinations, id: \.id) { d in
                        let detail = SettingsCopy.destinationDetail(d)
                        let kind = SettingsCopy.destinationKindLine(d)
                        SwitchRow(
                            title: d.name,
                            description: kind.map { "\($0) · \(detail.text)" } ?? detail.text,
                            descriptionColor: detail.failed ? Theme.pink : Theme.muted,
                            isOn: Binding(get: { d.enabled }, set: { toggle(d, $0) })
                        )
                    }
                }
            }
            if let destinations, destinations.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    Text(SettingsCopy.noDestinationsTitle)
                        .font(Theme.body(17, weight: .bold)).tracking(-0.17).foregroundStyle(Theme.foreground)
                    SettingsNote(text: SettingsCopy.noDestinationsBody, top: 6)
                }
                .padding(.bottom, 24)
            }

            if hasCloud == false { needsPlan }

            if hasCloud == true, let destinations, SettingsCopy.maskinNeedsConnect(destinations) {
                let maskin = SettingsCopy.maskinDestination(destinations)
                SettingsCard(title: "Apps", description: "An app only receives what you send it.") {
                    ButtonRow(title: "Maskin", description: SettingsCopy.maskinDescription(maskin),
                              actionLabel: connectingMaskin ? "Connecting…" : (maskin == nil ? "Connect with Maskin" : "Reconnect with Maskin"),
                              disabled: connectingMaskin) {
                                  if MaskinConnect.isEnabled { connectMaskin() } else { adding = "Maskin" }
                              }
                }
            }

            if hasCloud == true {
                Button { adding = "" } label: {
                    Text("Add a webhook").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .frame(maxWidth: .infinity).frame(minHeight: 50)
                        .settingsGlass(Capsule())
                }
                .settingsPress()
                SettingsNote(text: "Webhooks carry the outcome and, if you allow it, the transcript. Signed with a secret shown once.", top: 14)
            }
        }
        .task { await load() }
        .settingsDialog(isPresented: adding != nil) {
            NewWebhookDialog(initialName: adding ?? "", onClose: { adding = nil }, onSaved: { Task { await load() } })
                .id(adding)
        }
    }

    private func load() async {
        destinations = try? await model.core().sendToDestinations()
        if let core = try? await model.core() { hasCloud = await CloudAccess.hasPlan(core: core) }
    }

    /// Webhooks and integrations need a Cloud plan. The sheet opens only when the person taps: nothing here opens it by itself.
    private var needsPlan: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(PlanCopy.gateTitle())
                .font(Theme.body(17, weight: .bold)).tracking(-0.17).foregroundStyle(Theme.foreground)
                .fixedSize(horizontal: false, vertical: true)
            SettingsNote(text: PlanCopy.gateBody(), top: 6)
            if PlanConfig.sheetSellsPlans {
                Button { router.presentedSheet = .paywall } label: {
                    Text(PlanCopy.seePlans()).font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .frame(maxWidth: .infinity).frame(minHeight: 50)
                        .settingsGlass(Capsule())
                }
                .settingsPress()
                .padding(.top, 14)
            }
        }
        .padding(.bottom, 24)
    }

    /// One tap: Maskin's sign-in, then the destination is saved with the URL and secret Maskin made.
    private func connectMaskin() {
        guard !connectingMaskin else { return }
        connectingMaskin = true
        Task {
            defer { connectingMaskin = false }
            do {
                let core = try await model.core()
                if try await MaskinConnect.connect(core: core) != nil {
                    await load()
                    model.show("Connected to Maskin")
                }
            } catch {
                model.show(error.localizedDescription)
            }
        }
    }

    private func toggle(_ destination: SettingsDestination, _ enabled: Bool) {
        // The switch moves at once and goes back if the core refuses.
        if let index = destinations?.firstIndex(where: { $0.id == destination.id }) { destinations?[index].enabled = enabled }
        Task {
            do { _ = try await model.core().setDestinationEnabled(id: destination.id, enabled: enabled) }
            catch {
                model.show("Could not switch \(destination.name)")
                await load()
            }
        }
    }
}

// MARK: New webhook
private enum TestState: Equatable {
    case idle, busy
    case done(DestinationTest)

    static func == (a: TestState, b: TestState) -> Bool {
        switch (a, b) {
        case (.idle, .idle), (.busy, .busy): return true
        case (.done(let x), .done(let y)): return x.ok == y.ok && x.statusCode == y.statusCode && x.elapsedMs == y.elapsedMs
        default: return false
        }
    }
}

/// New webhook (design handoff §13): a centred card. The signing secret is generated here and shown once; "Save
/// destination" stays disabled until a test payload passes, and any change to what would be sent asks for a fresh test.
struct NewWebhookDialog: View {
    let initialName: String
    let onClose: () -> Void
    let onSaved: () -> Void

    @ObservedObject private var model = SettingsModel.shared
    @State private var name = ""
    @State private var url = ""
    @State private var secret = ""
    @State private var copied = false
    @State private var transcript = false
    @State private var consent = true
    @State private var test: TestState = .idle
    @State private var saving = false
    @State private var outcomeOn = true

    private var passed: Bool { if case .done(let r) = test { return r.ok }; return false }
    private var canSave: Bool { passed && !saving && !name.trimmingCharacters(in: .whitespaces).isEmpty }

    var body: some View {
        SettingsDialogCard(
            title: "New webhook",
            description: "Name, URL, signing secret, a test payload before it can be saved.",
            onDismiss: onClose
        ) {
            SettingsCard(bottom: 16) {
                InputRow(title: "Name", placeholder: "Zapier, n8n, your own server", text: edited($name))
                InputRow(title: "URL", placeholder: "https://", text: edited($url), mono: true, url: true)
                SettingsRow(title: "Signing secret") {
                    RowButton(title: copied ? "Copied" : "Copy", disabled: secret.isEmpty) {
                        UIPasteboard.general.string = secret
                        copied = true
                    }
                } below: {
                    VStack(alignment: .leading, spacing: 0) {
                        (Text("Every payload carries an HMAC-SHA256 signature in ")
                            + Text("X-Skjald-Signature").font(Theme.mono(13))
                            + Text(". Generated here, shown once."))
                            .rowDescriptionStyle().padding(.top, 3).fixedSize(horizontal: false, vertical: true)
                        Text(masked(secret)).font(Theme.mono(12)).foregroundStyle(Theme.muted).lineLimit(1)
                            .truncationMode(.tail).padding(.top, 8)
                    }
                }
            }

            SettingsCard(title: "What goes over", bottom: 16) {
                SwitchRow(title: "The outcome", description: "Summary, decisions, actions, your notes. Always on.",
                          isOn: $outcomeOn, disabled: true)
                SwitchRow(title: "Full transcript", description: "Every line with speaker and timestamp.", isOn: edited($transcript))
                SwitchRow(title: "Consent record", description: "Who was told, when, in which language.", isOn: edited($consent))
                ValueRow(title: "The recording", description: "Never. Audio does not leave the \(SettingsCopy.deviceWord) by webhook.", value: "Locked")
            }

            Button { Task { await runTest() } } label: {
                HStack(spacing: 10) {
                    if test == .busy { ProgressView().controlSize(.small).tint(Theme.muted) }
                    Text(testLabel).font(Theme.body(15, weight: .semibold))
                }
                .foregroundStyle(passed ? Theme.cyan : Theme.foreground)
                .frame(maxWidth: .infinity, minHeight: 48)
                .padding(.horizontal, 14).padding(.vertical, 12)
                .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(passed ? Theme.cyan.opacity(0.08) : Color.clear))
                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(passed ? Theme.cyan : Theme.dimmer, lineWidth: 1.5))
            }
            .buttonStyle(.plain)
            .disabled(url.trimmingCharacters(in: .whitespaces).isEmpty || test == .busy)
            .opacity(url.trimmingCharacters(in: .whitespaces).isEmpty || test == .busy ? 0.5 : 1)

            if case .done(let result) = test {
                let line2 = result.statusCode.map { "\($0) \(result.statusText ?? "")".trimmingCharacters(in: .whitespaces) }
                    ?? result.error ?? "No answer"
                Text("POST \(SettingsCopy.shortUrl(url.trimmingCharacters(in: .whitespaces)))\n\(line2) · \(result.elapsedMs) ms · sample payload, no real session" + (result.detail.map { "\n\($0)" } ?? ""))
                    .font(Theme.mono(12)).lineSpacing(5.2)
                    .foregroundStyle(passed ? Theme.lede : Theme.pink)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 14).padding(.vertical, 12)
                    .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.dimmer, lineWidth: 1))
                    .padding(.top, 10)
                    .accessibilityAddTraits(.updatesFrequently)
            }

            HStack(spacing: 10) {
                Button(action: onClose) {
                    Text("Cancel").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                        .padding(.horizontal, 20).frame(minHeight: 48)
                        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.surface.opacity(0.7)))
                        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(Theme.foreground.opacity(0.2), lineWidth: 0.5))
                }
                .buttonStyle(.plain)
                Button { Task { await save() } } label: {
                    Text("Save destination").font(Theme.body(15.5, weight: .semibold)).foregroundStyle(Theme.background)
                        .frame(maxWidth: .infinity).frame(minHeight: 48)
                        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.foreground))
                }
                .buttonStyle(.plain)
                .disabled(!canSave).opacity(canSave ? 1 : 0.4)
            }
            .padding(.top, 16)
        }
        .task {
            name = initialName
            if let core = try? await model.core() { secret = core.generateWebhookSecret() }
        }
    }

    /// "7f3a9c2e…b41d0c91e": enough to recognise, not to read over a shoulder.
    private func masked(_ secret: String) -> String {
        secret.count > 20 ? "\(secret.prefix(8))…\(secret.suffix(9))" : secret
    }

    /// Anything that changes what would be sent needs a fresh test.
    private func edited<T>(_ binding: Binding<T>) -> Binding<T> {
        Binding(get: { binding.wrappedValue }, set: { binding.wrappedValue = $0; test = .idle })
    }

    private var testLabel: String {
        switch test {
        case .busy: return "Sending a sample…"
        case .done(let r): return r.ok ? "Test passed · send again" : "Test failed · try again"
        case .idle: return "Send a test payload"
        }
    }

    private func runTest() async {
        if test == .busy { return }
        test = .busy
        do {
            let core = try await model.core()
            test = .done(try await core.testDestination(url: url.trimmingCharacters(in: .whitespaces), secret: secret,
                                                        sendTranscript: transcript, sendConsent: consent))
        } catch {
            test = .done(DestinationTest(ok: false, statusCode: nil, statusText: nil, elapsedMs: 0, error: model.message(error), detail: nil))
        }
    }

    private func save() async {
        guard canSave else { return }
        saving = true
        do {
            let core = try await model.core()
            let saved = try await core.createDestination(name: name, url: url.trimmingCharacters(in: .whitespaces), secret: secret,
                                                         sendTranscript: transcript, sendConsent: consent)
            await MaskinConnect.replaceSuperseded(by: saved, core: core)
            onClose()
            onSaved()
        } catch {
            model.show(model.message(error))
            saving = false
        }
    }
}
