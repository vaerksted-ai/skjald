import SwiftUI
import UIKit

/// Turning sync on (T-28): what it does in plain words, the history question, then the recovery code (first device:
/// made and shown once; second device without the key: asked for, with the checksum named as it is typed).
/// Presented as `AppRouter.Sheet.syncSetup`: a bottom sheet on iPhone, a system sheet on iPad, like the plan sheet.
///
/// The steps and their rules are `SyncSetup` (SyncRules.swift, tested). This draws them and calls `SyncModel`.
struct SyncSetupSheet: View {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var sync = SyncModel.shared
    @Environment(\.dismiss) private var dismiss

    @State private var flow = SyncSetup()
    /// The recovery code of the first device. Held in memory for as long as this screen shows it, then dropped.
    @State private var code: String?
    @State private var typedCode = ""
    @State private var previews: [SyncHistory: SyncHistoryPreview] = [:]

    var body: some View {
        VStack(spacing: 0) {
            topBar
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    switch flow.step {
                    case .explain: explain
                    case .history: history
                    case .working: working
                    case .showCode: showCode
                    case .enterCode: enterCode
                    case .finished: finished
                    }
                }
                .padding(.horizontal, 28)
                .padding(.top, 8)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background(Theme.background.ignoresSafeArea())
        .interactiveDismissDisabled(!flow.canDismissByGesture)
        .task { await loadPreviews() }
        .onDisappear { code = nil; typedCode = "" }
    }

    // MARK: Pieces

    private var topBar: some View {
        HStack {
            Spacer()
            if flow.canDismissByGesture {
                Button { dismiss() } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 15, weight: .semibold)).foregroundStyle(Theme.muted)
                        .frame(width: 44, height: 44)
                        .settingsGlass(Circle())
                }
                .settingsPress()
                .accessibilityLabel("Close")
            }
        }
        .padding(.horizontal, 16).padding(.top, 12)
        .frame(minHeight: 56)
    }

    private func heading(_ text: String) -> some View {
        Text(text)
            .font(Theme.body(26, weight: .bold)).tracking(-0.6)
            .foregroundStyle(Theme.foreground)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
    }

    private func paragraph(_ text: String, color: Color = Theme.lede) -> some View {
        Text(text)
            .font(Theme.body(16)).lineSpacing(4).foregroundStyle(color)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func primary(_ title: String, enabled: Bool = true, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(16, weight: .semibold)).foregroundStyle(Theme.onSunset)
                .frame(maxWidth: .infinity).frame(minHeight: 50)
                .background(Capsule().fill(Theme.sunsetDeep))
                .sunsetRim()
        }
        .settingsPress()
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.45)
    }

    private func secondary(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
                .frame(maxWidth: .infinity).frame(minHeight: 44)
        }
        .buttonStyle(.plain)
    }

    private var failureLine: some View {
        Group {
            if let failure = flow.failure {
                VStack(alignment: .leading, spacing: 6) {
                    Text(failure)
                        .font(Theme.body(14)).foregroundStyle(Theme.pink)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.updatesFrequently)
                    if flow.failureOffersPlans {
                        Button { dismiss(); router.presentedSheet = .paywall } label: {
                            Text("See plans").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan).frame(minHeight: 44)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    // MARK: Explain

    private var explain: some View {
        VStack(alignment: .leading, spacing: 18) {
            heading("Sync your meetings")
            paragraph("Your meetings appear on every phone, iPad and computer you sign in on. They are encrypted on this \(SettingsCopy.deviceWord) before they leave it, so Skjald Cloud cannot read them.")
            SyncExplainerContent(compact: true)
            primary("Continue") { flow.goToHistory() }
            secondary("Not now") { dismiss() }
        }
    }

    // MARK: History

    private var history: some View {
        VStack(alignment: .leading, spacing: 14) {
            heading(SettingsFlags.syncHistory ? "Sync past meetings?" : "Which meetings sync")
            if !SettingsFlags.syncHistory {
                paragraph("Only meetings you record from now on are synced. What is already on this \(SettingsCopy.deviceWord) stays here.")
                failureLine
                primary("Turn on sync") { Task { await enable(code: nil) } }
                secondary("Back") { flow.back() }
            } else {
            paragraph("New meetings always sync. Choose how much of what is already on this \(SettingsCopy.deviceWord) goes with them. You can add more later, never by surprise.")
            RadioListRows(
                label: "Past meetings to sync",
                options: SyncHistory.allCases.map { choice in
                    (value: choice.rawValue, label: choice.title, description: detail(for: choice))
                },
                selection: flow.history.rawValue,
                onSelect: { flow.history = SyncHistory(rawValue: $0) ?? .last30 })
            usage
            SwitchRow(title: "Wi-Fi only for past meetings", description: SyncHistory.wifiNote, isOn: Binding(
                get: { flow.wifiOnly }, set: { flow.wifiOnly = $0 }))
            failureLine
            primary("Turn on sync") { Task { await enable(code: nil) } }
            secondary("Back") { flow.back() }
            }
        }
    }

    private func detail(for choice: SyncHistory) -> String {
        guard let p = previews[choice] else { return choice == .new ? SyncHistory.detail(meetings: 0, hours: 0, choice: .new) : "Counting\u{2026}" }
        return SyncHistory.detail(meetings: Int(p.meetings), hours: p.hours, choice: choice)
    }

    /// "Stored now: 86 of 200 hours. This adds about 12."
    @ViewBuilder private var usage: some View {
        let s = sync.snapshot
        if let cap = s.hoursCap, cap > 0 {
            let add = previews[flow.history]?.hours ?? 0
            Text("Stored now: \(SyncCopy.hoursLine(used: s.hoursUsed, cap: cap)).\(add > 0 ? " This adds about \(SyncCopy.hours(add))." : "") Meetings over your plan's hours wait on this \(SettingsCopy.deviceWord); nothing is removed.")
                .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    // MARK: Working

    private var working: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading("Setting up sync")
            HStack(spacing: 12) {
                ProgressView().tint(Theme.cyan)
                Text("Making your key and registering this \(SettingsCopy.deviceWord). Keep Skjald open.")
                    .font(Theme.body(15)).foregroundStyle(Theme.muted).fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine)
        }
    }

    // MARK: Show the code (first device)

    private var showCode: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading("Your recovery code")
            paragraph("This code is the only way back in if you lose every device you sync with. Skjald cannot see it and cannot make it again for you.")
            paragraph("If you lose it and your devices, the meetings you synced cannot be opened by anyone, including us. Meetings still on a device stay on it.", color: Theme.muted)
            if let code {
                RecoveryCodeCard(code: code)
                Text("Save it in a password manager or write it down, away from this \(SettingsCopy.deviceWord). Copying keeps it on the clipboard for two minutes.")
                    .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                VStack(alignment: .leading, spacing: 8) {
                    Text("Type the first four characters to show you have it.")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                    SettingsTextField(placeholder: "First four characters", text: Binding(get: { flow.typedGroup }, set: { flow.typedGroup = $0 }), mono: true, radius: 14, height: 48)
                }
                primary("I have saved it", enabled: flow.canFinishCode(code: code)) {
                    SettingsHaptics.success()
                    sync.codeConfirmed()
                    self.code = nil
                    flow.codeSaved()
                }
            }
        }
    }

    // MARK: Enter the code (second device)

    private var enterCode: some View {
        let feedback = RecoveryCodeInput.feedback(typedCode)
        let line = RecoveryCodeInput.message(feedback)
        return VStack(alignment: .leading, spacing: 14) {
            heading("Enter your recovery code")
            paragraph("Your account already has synced meetings, and this \(SettingsCopy.deviceWord) does not have the key to open them. Enter the recovery code made when sync was first turned on.")
            SettingsTextField(placeholder: "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", text: Binding(
                get: { typedCode }, set: { typedCode = RecoveryCodeInput.grouped($0) }), mono: true, radius: 14, height: 50)
            if let line {
                Text(line.text)
                    .font(Theme.body(13.5))
                    .foregroundStyle(line.good ? Theme.cyan : (isIncomplete(feedback) ? Theme.dim : Theme.pink))
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            failureLine
            primary("Open my meetings", enabled: feedback == .valid) { Task { await enable(code: typedCode) } }
            Text("No code? Without it these meetings cannot be opened by anyone, including Skjald. Meetings on your other devices are not affected.")
                .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                .fixedSize(horizontal: false, vertical: true)
            secondary("Not now") { dismiss() }
        }
    }

    private func isIncomplete(_ f: RecoveryCodeInput.Feedback) -> Bool { if case .incomplete = f { return true } else { return false } }

    // MARK: Finished

    private var finished: some View {
        VStack(alignment: .leading, spacing: 16) {
            heading("Sync is on")
            paragraph(flow.secondDevice
                ? "This \(SettingsCopy.deviceWord) can open your synced meetings. They appear in the list as they arrive."
                : "This \(SettingsCopy.deviceWord) is syncing. New meetings go to your other devices as soon as they are written up.")
            if flow.history != .new && !flow.secondDevice {
                paragraph(flow.wifiOnly ? "Past meetings upload on Wi-Fi." : "Past meetings upload on any connection.", color: Theme.muted)
            }
            primary("Done") { dismiss() }
        }
    }

    // MARK: Actions

    private func loadPreviews() async {
        for choice in SyncHistory.allCases where choice != .new {
            if let p = await sync.preview(choice) { previews[choice] = p }
        }
    }

    private func enable(code typed: String?) async {
        flow.enableStarted()
        do {
            let result = try await sync.enable(history: flow.history, wifiOnly: flow.wifiOnly, recoveryCode: typed)
            code = result.newRecoveryCode
            flow.enableFinished(needsRecoveryCode: result.needsRecoveryCode, newRecoveryCode: result.newRecoveryCode != nil)
            if result.enabled && result.newRecoveryCode == nil { SettingsHaptics.success() }
        } catch let failure as SyncModel.Failure {
            flow.enableFailed(code: failure.code, message: failure.message)
        } catch {
            flow.enableFailed(code: "other", message: "")
        }
    }
}

/// A recovery code, large and selectable, in groups of four. Shown once; copying expires from the clipboard.
struct RecoveryCodeCard: View {
    let code: String

    private var groups: [String] { code.split(separator: "-").map(String.init) }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 10, alignment: .leading)], alignment: .leading, spacing: 12) {
                ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
                    Text(group)
                        .font(Theme.mono(24, weight: .semibold)).tracking(1.5)
                        .foregroundStyle(Theme.foreground)
                        .lineLimit(1).minimumScaleFactor(0.6)
                }
            }
            .textSelection(.enabled)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Recovery code. " + groups.map { $0.map(String.init).joined(separator: " ") }.joined(separator: ", "))
            HStack(spacing: 10) {
                RowButton(title: "Copy") { Self.copy(code) }
                ShareLink(item: code) {
                    Text("Share")
                        .font(Theme.body(13, weight: .semibold)).foregroundStyle(Theme.cyan)
                        .padding(.horizontal, 15).padding(.vertical, 8)
                        .settingsGlass(Capsule())
                        .frame(minHeight: 44)
                }
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .settingsGlass(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }

    /// On this device only, and gone after two minutes.
    static func copy(_ code: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: code]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(120)])
        SettingsHaptics.success()
    }
}
