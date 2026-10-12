import SwiftUI

/// The dialogs the Sync block can ask for. `CloudPage` owns the state and draws them (a dialog is an overlay of the
/// whole page, as its other dialogs are).
enum SyncDialog: Identifiable, Equatable {
    case turnOff, deleteCopy, history
    var id: Self { self }
}

/// Settings > Skjald Cloud > Sync (T-28 / T-15). Only added to the page when `SettingsFlags.sync` is on and the person
/// is signed in. The switch is off by default and turns on through the setup sheet; turning it off asks first.
struct SyncBlock: View {
    /// Signed in with a plan (or a beta key, where the service decides).
    let subscriber: Bool
    @Binding var dialog: SyncDialog?

    @ObservedObject private var sync = SyncModel.shared
    @EnvironmentObject private var router: AppRouter

    private var s: SyncSnapshot { sync.snapshot }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("SYNC").font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                .accessibilityAddTraits(.isHeader).padding(.bottom, 8)
            SettingsCard(bottom: 10) {
                SwitchRow(
                    title: "Sync meetings",
                    description: subscriber || s.enabled
                        ? "Your meetings on every device you sign in on, end-to-end encrypted. Audio stays where it was recorded."
                        : "Sync is part of every Skjald Cloud plan. Choose a plan to turn it on.",
                    isOn: Binding(
                        get: { s.enabled },
                        set: { on in if on { router.presentedSheet = .syncSetup } else { dialog = .turnOff } }),
                    disabled: !subscriber && !s.enabled)
                if s.enabled {
                    ValueRow(title: SyncCopy.devicesLine(devices: s.devices, lastSynced: s.lastSyncedAt, now: Date())) {
                        router.push(.settingsPage(SettingsPageKey.syncDevices.rawValue))
                    }
                    hoursRow
                    pastRow
                }
                ValueRow(title: "What syncs") { router.push(.settingsPage(SettingsPageKey.syncExplainer.rawValue)) }
                if s.enabled || sync.codeUnconfirmed {
                    ValueRow(title: "Recovery code", value: sync.codeUnconfirmed ? "Not confirmed" : nil) {
                        router.push(.settingsPage(SettingsPageKey.syncRecovery.rawValue))
                    }
                }
                if s.enabled && s.paused == nil {
                    syncNowRow
                }
                if s.enabled || s.paused == "erased" {
                    Button { dialog = .deleteCopy } label: {
                        HStack {
                            Text("Delete my synced copy").rowTitleStyle(color: Theme.pink)
                            Spacer(minLength: 0)
                        }
                        .padding(.vertical, 15).frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint("Erases what Skjald Cloud holds for sync. Meetings on this \(SettingsCopy.deviceWord) stay.")
                }
            }
            if sync.codeUnconfirmed, s.enabled {
                Text("You have not confirmed that you saved your recovery code. Open Recovery code and make a new one.")
                    .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.pink)
                    .fixedSize(horizontal: false, vertical: true).padding(.bottom, 8)
            }
            noticeView
        }
    }

    // MARK: Rows

    private var hoursRow: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text("Synced hours").rowTitleStyle()
                Spacer(minLength: 8)
                Text(SyncCopy.hoursLine(used: s.hoursUsed, cap: s.hoursCap))
                    .font(Theme.mono(12)).foregroundStyle(Theme.muted)
            }
            if s.hoursCap != nil {
                SettingsMeter(fraction: SyncCopy.hoursFraction(used: s.hoursUsed, cap: s.hoursCap)).accessibilityHidden(true)
            }
        }
        .padding(.vertical, 15).frame(minHeight: 44)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(SyncCopy.hoursSpoken(used: s.hoursUsed, cap: s.hoursCap))
    }

    @ViewBuilder private var pastRow: some View {
      if SettingsFlags.syncHistory {
        let word: String = {
            switch SyncHistory(rawValue: s.history ?? "") {
            case .new?: return "New only"
            case .last30?: return "Last 30 days"
            case .all?: return "Everything"
            case nil: return ""
            }
        }()
        if SyncHistory.wider(than: s.history).isEmpty || s.history == nil {
            ValueRow(title: "Past meetings", value: word)
        } else {
            ValueRow(title: "Past meetings", value: word) { dialog = .history }
        }
      }
    }

    private var syncNowRow: some View {
        Button { SettingsHaptics.select(); sync.syncNowByHand() } label: {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(sync.running ? "Syncing\u{2026}" : "Sync now").rowTitleStyle(color: Theme.cyan)
                    if s.pending > 0 {
                        Text("\(s.pending) \(s.pending == 1 ? "change" : "changes") waiting").rowDescriptionStyle()
                    }
                }
                Spacer(minLength: 0)
                if sync.running { ProgressView().tint(Theme.cyan) }
            }
            .padding(.vertical, 15).frame(minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(sync.running)
    }

    // MARK: Notice

    @ViewBuilder private var noticeView: some View {
        if let n = sync.notice {
            VStack(alignment: .leading, spacing: 4) {
                Text(n.text)
                    .font(Theme.body(13.5)).lineSpacing(3)
                    .foregroundStyle(n.needsAttention ? Theme.pink : Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
                if let label = actionLabel(n.action) {
                    Button { perform(n.action) } label: {
                        Text(label).font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan).frame(minHeight: 44, alignment: .leading)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.bottom, 8)
        }
    }

    private func actionLabel(_ a: SyncNotice.Action) -> String? {
        switch a {
        case .plans: return "See plans"
        case .recoveryCode: return "Enter recovery code"
        case .devices: return "Open Devices"
        case .turnOff: return "Turn sync off here"
        case .turnOn: return "Turn sync on again"
        case .signIn, .update, .none: return nil
        }
    }

    private func perform(_ a: SyncNotice.Action) {
        switch a {
        case .plans: router.presentedSheet = .paywall
        case .recoveryCode: router.push(.settingsPage(SettingsPageKey.syncRecovery.rawValue))
        case .devices: router.push(.settingsPage(SettingsPageKey.syncDevices.rawValue))
        case .turnOff: dialog = .turnOff
        case .turnOn: router.presentedSheet = .syncSetup
        case .signIn, .update, .none: break
        }
    }
}

/// The note on the Cloud page while signed out and sync is on: sync is paused, nothing is lost.
struct SyncSignedOutNote: View {
    @ObservedObject private var sync = SyncModel.shared
    var body: some View {
        if SettingsFlags.sync, sync.snapshot.enabled {
            Text("Sync is paused until you sign in. Meetings on this \(SettingsCopy.deviceWord) stay as they are, and nothing is removed.")
                .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.pink)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Draws the dialog for `SyncDialog`.
struct SyncDialogView: View {
    let dialog: SyncDialog
    let close: () -> Void

    var body: some View {
        switch dialog {
        case .turnOff: TurnOffSyncDialog(close: close)
        case .deleteCopy: DeleteSyncedCopyDialog(close: close)
        case .history: ExtendHistoryDialog(close: close)
        }
    }
}

// MARK: Turn off

/// "Keep a copy on this phone?" Keeping is the only thing sync ever does to local meetings: turning it off never deletes
/// one, here or on another device, and the dialog says so.
struct TurnOffSyncDialog: View {
    let close: () -> Void
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        SettingsDialogCard(
            title: "Keep a copy on this \(SettingsCopy.deviceWord)?",
            description: "Turning sync off stops this \(SettingsCopy.deviceWord) from sending and receiving meetings. Every meeting on it stays here, and nothing is deleted on your other devices. Your synced copy stays in Skjald Cloud unless you delete it.",
            onDismiss: { if !busy { close() } }) {
            if let error {
                Text(error).font(Theme.body(13)).foregroundStyle(Theme.pink).padding(.bottom, 12)
            }
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                RowButton(title: "Cancel", disabled: busy, action: close)
                RowButton(title: busy ? "Turning off\u{2026}" : "Keep a copy and turn off", disabled: busy) { Task { await off() } }
            }
        }
    }

    private func off() async {
        busy = true; error = nil; defer { busy = false }
        do { try await SyncModel.shared.disable(deleteSyncedCopy: false); SettingsHaptics.success(); close() }
        catch let f as SyncModel.Failure { error = f.text }
        catch { self.error = "Sync could not be turned off. Try again." }
    }
}

// MARK: Delete my synced copy

/// A separate, explicit choice, typed like "Delete everything": it erases the copy in Skjald Cloud, the other devices
/// stop syncing and keep what they have, and meetings on this phone stay. If the service cannot be reached nothing changes.
struct DeleteSyncedCopyDialog: View {
    let close: () -> Void
    private enum Step { case ask, type, working, done }
    @State private var step: Step = .ask
    @State private var typed = ""
    @State private var error: String?

    var body: some View {
        SettingsDialogCard(title: step == .done ? "Synced copy deleted." : "Delete my synced copy?", description: description,
                           onDismiss: { if step != .working { close() } }) {
            switch step {
            case .ask:
                HStack(spacing: 10) {
                    Spacer(minLength: 0)
                    RowButton(title: "Keep", action: close)
                    RowButton(title: "Continue", destructive: true) { step = .type }
                }
            case .type:
                SettingsTextField(placeholder: SyncCopy.deleteCopyPhrase, text: $typed, radius: 14, height: 44) { Task { await run() } }
                    .padding(.bottom, 16)
                if let error { Text(error).font(Theme.body(13)).foregroundStyle(Theme.pink).padding(.bottom, 12) }
                HStack(spacing: 10) {
                    Spacer(minLength: 0)
                    RowButton(title: "Keep", action: close)
                    RowButton(title: "Delete synced copy", destructive: true, disabled: !SyncCopy.deleteCopyPhraseMatches(typed)) { Task { await run() } }
                }
            case .working:
                HStack(spacing: 12) {
                    ProgressView().tint(Theme.pink)
                    Text("Deleting. Keep Skjald open.").font(Theme.body(14)).foregroundStyle(Theme.muted)
                }
                .accessibilityElement(children: .combine)
            case .done:
                HStack { Spacer(minLength: 0); RowButton(title: "Done", action: close) }
            }
        }
    }

    private var description: String? {
        switch step {
        case .ask:
            return "This erases everything Skjald Cloud holds for sync: write-ups, notes and transcripts. Your other devices lose sync and keep what they have. Meetings on this \(SettingsCopy.deviceWord) stay. This cannot be undone."
        case .type: return "To go on, type \(SyncCopy.deleteCopyPhrase) below."
        case .working: return nil
        case .done: return "Sync is off on this \(SettingsCopy.deviceWord). Your meetings here are untouched."
        }
    }

    private func run() async {
        guard SyncCopy.deleteCopyPhraseMatches(typed) else { return }
        step = .working; error = nil
        do { try await SyncModel.shared.disable(deleteSyncedCopy: true); step = .done; SettingsHaptics.success() }
        catch let f as SyncModel.Failure { error = f.text + " Nothing was changed."; step = .type }
        catch { self.error = "The synced copy could not be deleted. Nothing was changed."; step = .type }
    }
}

// MARK: Past meetings

/// Widening the history window: only wider choices are offered, each with what it adds.
struct ExtendHistoryDialog: View {
    let close: () -> Void
    @ObservedObject private var sync = SyncModel.shared
    @State private var previews: [SyncHistory: SyncHistoryPreview] = [:]
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        let options = SyncHistory.wider(than: sync.snapshot.history)
        SettingsDialogCard(
            title: "Sync older meetings?",
            description: "This adds past meetings to what syncs. It cannot be narrowed later, and nothing is added without you.",
            onDismiss: { if !busy { close() } }) {
            if let error { Text(error).font(Theme.body(13)).foregroundStyle(Theme.pink).padding(.bottom, 12) }
            VStack(alignment: .leading, spacing: 10) {
                ForEach(options, id: \.self) { choice in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(choice.title).font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                        Text(previews[choice].map { SyncHistory.detail(meetings: Int($0.meetings), hours: $0.hours, choice: choice) } ?? "Counting\u{2026}")
                            .font(Theme.body(13)).foregroundStyle(Theme.muted)
                        RowButton(title: "Add these", disabled: busy) { Task { await add(choice) } }
                    }
                }
                Text(SyncHistory.wifiNote).font(Theme.body(13)).foregroundStyle(Theme.dim)
                HStack { Spacer(minLength: 0); RowButton(title: "Not now", disabled: busy, action: close) }
            }
        }
        .task {
            for choice in options { if let p = await sync.preview(choice) { previews[choice] = p } }
        }
    }

    private func add(_ choice: SyncHistory) async {
        busy = true; error = nil; defer { busy = false }
        do { try await sync.extendHistory(to: choice); close() }
        catch let f as SyncModel.Failure { error = f.text }
        catch { self.error = "That could not be added. Try again." }
    }
}
