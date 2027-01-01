import SwiftUI

/// Settings > Account and Settings > Processing (design handoff v2 3c, T-15), one type with two sections.
///
/// Account: signed out, one "Sign in or create account" button (`AccountSignInPage`: Apple or an emailed code). Signed
/// in, the plan and what is left of it, what was sent this month, what leaves the phone, the subscription, account
/// deletion and sign out. Processing: where new meetings are written up (On phone / Ask each time / Cloud / Cloud only),
/// with Cloud never selectable without a connection.
///
/// Nothing leaves the phone unless the core resolves a meeting to Cloud: a mode that wants Cloud while this phone is
/// not connected is still processed on the device, and the page says so. The service address and the key are typed on
/// the Account page ("Your own server") only when `SettingsFlags.ownServer` is on, and always in DEBUG builds (never
/// stored in the code).
struct CloudPage: View {
    /// The page is two screens of Settings: the Account (plan, usage, subscription, sign out) and Processing (where new
    /// meetings are written up). They share the state and the actions, so they share the type.
    enum Section { case account, processing }
    var section: Section = .account

    @EnvironmentObject private var store: TimelineStore
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var plans = PlanModel.shared
    @ObservedObject private var model = SettingsModel.shared

    @State private var status: CloudAccountStatus?
    @State private var processOn: CloudProcessOn?
    @State private var sentThisMonth: UInt64?
    @State private var removableMb = 0
    @State private var hviskeInstalled = false
    @State private var serviceURL = ""
    @State private var key = ""
    @State private var busy = false
    @State private var message: String?
    @State private var confirming: Confirmation?
    /// The Sync block's dialogs (Features/Sync). Never set while `SettingsFlags.sync` is off.
    @State private var syncDialog: SyncDialog?

    private enum Confirmation: Identifiable {
        case removeModels, deleteAccount, signOut
        var id: Self { self }
    }

    private var signedIn: Bool { status?.signedIn == true }
    private var mode: PlanLogic.WriteMode { PlanLogic.WriteMode(rawValue: processOn?.chosen ?? "device") ?? .device }
    /// A beta key is connected but has no account and no plan: the service decides for it.
    private var isBetaKey: Bool { status?.tokenKind == "static" }
    /// Debug builds always show the service rows; a release build shows them as "Your own server" once the flag is on.
    private var showServerBlock: Bool { SettingsFlags.ownServer || Self.isDebugBuild }
    private static var isDebugBuild: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            switch section {
            case .account:
                planBlock
                if showServerBlock { serviceBlock }
                if signedIn { rowsBlock }
                if SettingsFlags.sync && signedIn { SyncBlock(subscriber: !needsPlan, dialog: $syncDialog) }
            case .processing:
                writeUpsBlock
                if !signedIn { signInNudge }
                Text(footnote)
                    .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let message {
                Text(message)
                    .font(Theme.body(14)).foregroundStyle(Theme.pink)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            if section == .account && signedIn { accountBlock }
        }
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
        .task { await load() }
        .onChange(of: router.presentedSheet) { sheet in if sheet == nil { Task { await load() } } }
        .settingsDialog(isPresented: syncDialog != nil) {
            if let d = syncDialog { SyncDialogView(dialog: d, close: { syncDialog = nil }) }
        }
        .settingsDialog(isPresented: confirming == .removeModels) {
            SettingsConfirmDialog(
                title: "Remove the downloaded models?",
                body_: "The speech and writing models on this \(SettingsCopy.deviceWord) are deleted and its space is freed. You can download them again in Settings > Models. Meetings and outcomes stay.\(hviskeInstalled ? " Hviske stays: it cannot be removed here." : "")",
                confirmLabel: "Remove", keepLabel: "Keep",
                onKeep: { confirming = nil }, onConfirm: { confirming = nil; Task { await removeModels() } })
        }
        .settingsDialog(isPresented: confirming == .deleteAccount) {
            SettingsConfirmDialog(
                title: "Delete your Skjald Cloud account?",
                body_: "Your account, its usage record and anything Skjald Cloud still holds are deleted, and this phone signs out. Meetings on this \(SettingsCopy.deviceWord) stay. This does not cancel the subscription: do that in Settings > Apple ID > Subscriptions.",
                confirmLabel: "Delete account", keepLabel: "Keep",
                onKeep: { confirming = nil }, onConfirm: { confirming = nil; Task { await deleteAccount() } })
        }
        .settingsDialog(isPresented: confirming == .signOut) {
            SettingsConfirmDialog(
                title: "Sign out of Skjald Cloud?",
                body_: "New meetings are written up on this \(SettingsCopy.deviceWord) until you sign in again. Your plan stays with your account.\(SettingsFlags.sync && SyncModel.shared.snapshot.enabled ? " Sync stops until you sign in again. Every meeting on this \(SettingsCopy.deviceWord) stays, and nothing is deleted from your other devices." : "")",
                confirmLabel: "Sign out", keepLabel: "Stay signed in",
                onKeep: { confirming = nil }, onConfirm: { confirming = nil; Task { await signOut() } })
        }
    }

    // MARK: Plan

    private var planBlock: some View {
        VStack(alignment: .leading, spacing: 8) {
            label("Plan")
            if let status, status.signedIn {
                if PlanLogic.showsAllowance(tierName: status.tierName, storePlan: plans.plan),
                   let allowance = PlanLogic.allowance(usedWords: status.usageWords, limitWords: status.usageLimitWords) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(planName(status)).font(Theme.body(17, weight: .semibold)).foregroundStyle(Theme.foreground)
                        Spacer(minLength: 8)
                        Text(allowance.label).font(Theme.mono(12)).foregroundStyle(Theme.muted)
                            .accessibilityLabel(allowance.spoken)
                    }
                    SettingsMeter(fraction: allowance.usedFraction).accessibilityHidden(true)
                } else {
                    Text(planName(status)).font(Theme.body(17, weight: .semibold)).foregroundStyle(Theme.foreground)
                }
                Text(accountLine(status)).font(Theme.body(13)).foregroundStyle(Theme.dim)
                if status.stale { Text("Status may be out of date.").font(Theme.body(13)).foregroundStyle(Theme.dim) }
                if PlanConfig.sheetSellsPlans && status.tierName == nil && !plans.plan.isPaid && !isBetaKey { seePlans }
            } else if status == nil {
                Text("Checking\u{2026}").font(Theme.body(17, weight: .semibold)).foregroundStyle(Theme.foreground)
            } else {
                Text("Not signed in").font(Theme.body(17, weight: .semibold)).foregroundStyle(Theme.foreground)
                Text(status?.error ?? "You don\u{2019}t need an account to use Skjald. Sign in or create an account to use Skjald Cloud, which writes meetings up in about a minute, only the ones you choose. Everything else stays on the \(SettingsCopy.deviceWord).")
                    .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.muted)
                    .fixedSize(horizontal: false, vertical: true)
                signInButton
                SyncSignedOutNote()
            }
        }
    }

    private var signInButton: some View {
        Button { router.push(.settingsPage(SettingsPageKey.signIn.rawValue)) } label: {
            Text("Sign in or create account").font(Theme.body(15, weight: .semibold)).foregroundStyle(Color.white)
                .padding(.horizontal, 22).frame(minHeight: 44)
                .background(Capsule().fill(Theme.sunsetDeep))
                .sunsetRim()
        }
        .settingsPress()
        .padding(.top, 6)
    }

    /// Processing, signed out: the Cloud choices need an account, and this says where to get one.
    private var signInNudge: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Skjald Cloud needs an account. Until you sign in, every meeting is written up on this \(SettingsCopy.deviceWord).")
                .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
            signInButton
        }
    }

    private var seePlans: some View {
        Button { router.presentedSheet = .paywall } label: {
            Text("See plans").font(Theme.body(15, weight: .semibold)).foregroundStyle(Color.white)
                .padding(.horizontal, 22).frame(minHeight: 44)
                .background(Capsule().fill(Theme.sunsetDeep))
                .sunsetRim()
        }
        .settingsPress()
        .padding(.top, 6)
    }

    private func planName(_ status: CloudAccountStatus) -> String {
        if let name = status.tierName { return name }
        return plans.plan.isPaid ? plans.plan.name : "No plan"
    }

    private func accountLine(_ status: CloudAccountStatus) -> String {
        if isBetaKey { return "Connected with a beta key. No plan or allowance applies." }
        let renews = PlanLogic.localDay(status.subscriptionExpiresAt) ?? plans.plan.renewsOn
        let renewing = status.subscriptionStatus == nil ? plans.plan.autoRenews : status.willRenew
        return PlanLogic.accountLine(email: status.email, renewsOn: renews, willRenew: renewing)
    }

    // MARK: Write-ups

    private var writeUpsBlock: some View {
        VStack(alignment: .leading, spacing: 10) {
            label("New meetings are written up")
            // Signed out there is one possible answer, so no control: a picker with every choice greyed out only confuses.
            if signedIn {
                WriteUpModePicker(selection: mode, signedIn: signedIn, disabled: busy) { next in Task { await setProcessOn(next.rawValue) } }
            }
            Text(mode.explanation(device: SettingsCopy.deviceWord))
                .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
            if let processOn, processOn.chosen == "cloud", processOn.effective != "cloud" {
                Text("Cloud is chosen, but this \(SettingsCopy.deviceWord) is not connected, so meetings are still written up here.")
                    .font(Theme.body(13)).foregroundStyle(Theme.pink)
            }
            if PlanLogic.offersModelRemoval(mode, removableMb: removableMb) {
                Button { confirming = .removeModels } label: {
                    Text(PlanLogic.removeModelsTitle(removableMb: removableMb))
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .padding(.horizontal, 18).frame(minHeight: 44)
                        .settingsGlass(Capsule())
                }
                .settingsPress()
                .padding(.top, 4)
                if hviskeInstalled {
                    Text("Hviske, the Danish speech model, stays: it cannot be removed here.")
                        .font(Theme.body(13)).foregroundStyle(Theme.dim)
                }
            }
        }
    }

    // MARK: Rows

    private var rowsBlock: some View {
        SettingsCard(bottom: 0) {
            ValueRow(title: "Sent to Cloud this month", value: sentThisMonth.map { "\($0) \($0 == 1 ? "meeting" : "meetings")" } ?? "\u{2014}")
            ValueRow(title: "What leaves the phone") { router.push(.settingsPage(SettingsPageKey.record.rawValue)) }
            Button { Task { await plans.manage() } } label: {
                HStack {
                    Text("Manage subscription").rowTitleStyle(color: Theme.cyan)
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 15).frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }

    private var accountBlock: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { confirming = .deleteAccount } label: {
                Text("Delete Skjald Cloud account")
                    .font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.pink)
                    .frame(minHeight: 44, alignment: .leading)
            }
            .disabled(busy)
            Button { confirming = .signOut } label: {
                Text("Sign out of Skjald Cloud")
                    .font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.pink)
                    .frame(minHeight: 44, alignment: .leading)
            }
            .disabled(busy)
        }
    }

    /// Where the service is, and an app key from that service's own key list (no account, no plan, no quota). In a
    /// release build this is "Your own server": a customer's IT runs the service and the recordings sent to Cloud go there.
    private var serviceBlock: some View {
        VStack(alignment: .leading, spacing: 10) {
            label(Self.isDebugBuild ? "Service (debug build)" : "Your own server")
            if !Self.isDebugBuild {
                Text(isBetaKey
                    ? "Connected to \(status?.serviceUrl ?? "your server"). Meetings you send to Cloud go there, not to V\u{00E6}rksted Cloud."
                    : "Optional. Connect to a Skjald Cloud server your organisation runs. Meetings you send to Cloud go there, not to V\u{00E6}rksted Cloud, and the privacy text elsewhere in the app describes V\u{00E6}rksted Cloud and does not apply.")
                    .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            field("https://\u{2026} address of the server", text: $serviceURL, secure: false)
            field(Self.isDebugBuild ? "Beta key" : "App key", text: $key, secure: true)
            HStack(spacing: 12) {
                Button { Task { await connect() } } label: {
                    Text("Connect")
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(Color.white)
                        .padding(.horizontal, 22).frame(height: 44)
                        .background(Capsule().fill(Theme.sunsetDeep))
                        .sunsetRim()
                }
                .disabled(busy || serviceURL.trimmingCharacters(in: .whitespaces).isEmpty || key.isEmpty)
                .opacity(busy || key.isEmpty ? 0.5 : 1)
                if signedIn {
                    Button { Task { await disconnect() } } label: {
                        Text("Disconnect")
                            .font(Theme.body(15, weight: .semibold))
                            .foregroundStyle(Theme.foreground)
                            .padding(.horizontal, 18).frame(height: 44)
                            .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                    }
                    .disabled(busy)
                }
            }
        }
    }

    @ViewBuilder
    private func field(_ placeholder: String, text: Binding<String>, secure: Bool) -> some View {
        Group {
            if secure {
                SecureField(placeholder, text: text)
            } else {
                TextField(placeholder, text: text)
                    .keyboardType(.URL)
            }
        }
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
        .font(Theme.body(16))
        .foregroundStyle(Theme.foreground)
        .padding(.horizontal, 16)
        .frame(height: 50)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.glass))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
    }

    // MARK: Pieces

    private func label(_ text: String) -> some View {
        Text(text.uppercased())
            .font(Theme.mono(12)).tracking(1.68)
            .foregroundStyle(Theme.dim)
            .accessibilityAddTraits(.isHeader)
    }

    /// What Cloud does, in the words of cloud/README.md: the audio is deleted when transcription ends, the app deletes
    /// the result once it has it, and the server expires anything left after `PlanConfig.retentionWords`. A meeting
    /// that already has a transcript sends the text, not the audio.
    private var footnote: String {
        "A meeting sent to Skjald Cloud is transcribed and written up there. Its audio is deleted when transcription ends, and a result the server still holds expires after \(PlanConfig.retentionWords). A meeting that already has a transcript sends the text, not the audio. Meetings written up on the \(SettingsCopy.deviceWord) send nothing."
    }

    // MARK: Actions

    private func load() async {
        do {
            let core = try await store.coreHandle()
            status = await core.cloudStatus()
            processOn = await core.cloudProcessOn()
            sentThisMonth = await core.cloudMeetingsThisMonth()
            await loadRemovable(core)
        } catch {
            message = Self.plain(error)
        }
    }

    /// The size of the models this page can remove: every speech and writing model on the phone. A bundled hviske is
    /// not counted and not touched (`ModelsPage` cannot remove it either).
    private func loadRemovable(_ core: SkjaldCore) async {
        var total = 0
        for r in ((try? core.speechModels(provider: "localWhisper")) ?? []) + ((try? core.speechModels(provider: "parakeet")) ?? []) {
            if case .available = r.state { total += Int(r.sizeMb) }
        }
        for r in (try? await core.builtinModels()) ?? [] {
            if case .available = r.state { total += Int(r.sizeMb) }
        }
        removableMb = total
        hviskeInstalled = core.enginesCapabilities().hviske && core.enginesHviskeStatus().installed
    }

    private func removeModels() async {
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            for r in ((try? core.speechModels(provider: "localWhisper")) ?? []) + ((try? core.speechModels(provider: "parakeet")) ?? []) {
                if case .available = r.state { try await core.deleteSpeechModel(provider: r.provider, name: r.name) }
            }
            for r in (try? await core.builtinModels()) ?? [] {
                if case .available = r.state { try await core.deleteBuiltinModel(name: r.name) }
            }
            await loadRemovable(core)
        } catch {
            message = Self.plain(error)
        }
    }

    /// Cloud is for paid plans. A person signed in with an account (an email) and no plan, neither on the
    /// service nor in StoreKit, gets the plan sheet instead of Cloud. A beta-key connection has no account and is
    /// left alone: the service decides for it.
    private var needsPlan: Bool {
        guard let status, status.signedIn, status.email != nil else { return false }
        return status.tierName == nil && !plans.plan.isPaid
    }

    private func setProcessOn(_ word: String) async {
        if word != "device", word != "cloud_only", needsPlan {
            router.presentedSheet = .paywall
            return
        }
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            processOn = try await core.cloudSetProcessOn(mode: word)
            // Takes waiting for Cloud follow the new choice: tried again, or handed to the phone.
            NotificationCenter.default.post(name: .skjaldCloudAccountChanged, object: nil)
            // The watch words and routes its recordings by it.
            await WatchConnection.shared.pushContext()
        } catch {
            message = Self.plain(error)
            if let core = try? await store.coreHandle() { processOn = await core.cloudProcessOn() }
        }
    }

    private func signOut() async {
        busy = true; message = nil
        defer { busy = false }
        guard let core = try? await store.coreHandle() else { return }
        await core.cloudSignOut()
        // Ask each time and Cloud need a connection; Cloud only is the person's onboarding choice and stays.
        if let chosen = processOn?.chosen, chosen == "ask" || chosen == "cloud" { _ = try? await core.cloudSetProcessOn(mode: "device") }
        await WatchConnection.shared.pushContext()
        await SyncModel.shared.signedOut()
        await load()
    }

    private func deleteAccount() async {
        busy = true; message = nil
        defer { busy = false }
        guard let core = try? await store.coreHandle() else { return }
        let result = await core.cloudDeleteAccount()
        if !result.serviceDeleted {
            message = result.message ?? "The account could not be deleted right now. Try again."
        }
        if let chosen = processOn?.chosen, chosen == "ask" || chosen == "cloud" { _ = try? await core.cloudSetProcessOn(mode: "device") }
        await WatchConnection.shared.pushContext()
        await SyncModel.shared.signedOut()
        await load()
    }

    private func connect() async {
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            status = try await core.cloudConnect(url: serviceURL.trimmingCharacters(in: .whitespaces), token: key)
            key = ""
            processOn = await core.cloudProcessOn()
        } catch {
            message = Self.plain(error)
        }
    }

    private func disconnect() async {
        busy = true; message = nil
        defer { busy = false }
        do {
            let core = try await store.coreHandle()
            try await core.cloudDisconnect()
            status = await core.cloudStatus()
            processOn = await core.cloudProcessOn()
        } catch {
            message = Self.plain(error)
        }
    }

    private static func plain(_ error: Error) -> String {
        if case SkjaldError.Failed(let message) = error { return message }
        return String(describing: error)
    }
}

/// The four write-up modes as one glass pill (the settings agent's `SegmentedControl` is equal-width; "Ask each time"
/// and "Cloud only" need more room, as in the mock). A segment that needs a connection is dimmed and does nothing
/// while signed out.
private struct WriteUpModePicker: View {
    let selection: PlanLogic.WriteMode
    let signedIn: Bool
    var disabled = false
    let onSelect: (PlanLogic.WriteMode) -> Void

    private func weight(_ mode: PlanLogic.WriteMode) -> CGFloat {
        switch mode {
        case .device: return 1.1
        case .ask: return 1.4
        case .cloud: return 0.9
        case .cloudOnly: return 1.2
        }
    }

    var body: some View {
        HStack(spacing: 2) {
            ForEach(PlanLogic.WriteMode.allCases, id: \.self) { mode in
                let on = selection == mode
                let allowed = PlanLogic.selectable(mode, signedIn: signedIn)
                Button {
                    if !on && allowed { SettingsHaptics.select(); onSelect(mode) }
                } label: {
                    Text(mode.label)
                        .font(Theme.body(12.5, weight: .semibold))
                        .lineLimit(1).minimumScaleFactor(0.8)
                        .foregroundStyle(on ? Theme.foreground : Theme.muted)
                        .padding(.horizontal, 4)
                        .frame(maxWidth: .infinity)
                        .frame(height: 36)
                        .background(Capsule().fill(on ? Theme.segOn : Color.clear))
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .layoutPriority(Double(weight(mode)))
                .opacity(allowed ? 1 : 0.4)
                .accessibilityLabel(mode.label)
                .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
                .accessibilityHint(allowed ? "" : "Sign in to Skjald Cloud first")
            }
        }
        .padding(3)
        .settingsGlass(Capsule())
        .opacity(disabled ? 0.5 : 1)
        .allowsHitTesting(!disabled)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Where new meetings are written up")
    }
}
