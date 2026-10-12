import SwiftUI

// The sync pages Settings opens (T-28): "What syncs", Devices and Recovery code. Shared by iPhone and iPad like every
// Settings page (`SettingsPageScreen` draws the header). Nothing here is reachable unless `SettingsFlags.sync` is on.

// MARK: What syncs

/// What syncs, what never does, how it is protected and what the service can see. One text, used by the enable sheet
/// (compact: the headline of each part) and by the "What syncs" page (everything). The facts are docs/SYNC_CRYPTO.md
/// section 5 and docs/SYNC_DESIGN.md; if either changes, this changes with it.
struct SyncExplainerContent: View {
    var compact = false

    private struct Part: Identifiable {
        let id: String
        let title: String
        let short: String
        let long: String
    }

    private var parts: [Part] {
        [
            Part(id: "syncs", title: "What syncs",
                 short: "Titles, tags, write-ups, to-do ticks, notes you typed, and the transcript with your corrections. Speaker names go as text.",
                 long: "Titles, tags, write-ups, to-do ticks, notes you typed, and the transcript with your corrections. Speaker names go as text, so a name you gave a voice appears on your other devices."),
            Part(id: "never", title: "What never syncs",
                 short: "Audio, voice prints and calendar sign-ins. Audio stays on the \(SettingsCopy.deviceWord) that recorded it.",
                 long: "Audio, voice prints and calendar sign-ins. Audio stays on the device that recorded it: your other devices get the text and can play nothing back. Each device learns voices on its own."),
            Part(id: "encrypted", title: "End-to-end encrypted",
                 short: "Encrypted on this \(SettingsCopy.deviceWord) before it is sent. Skjald cannot read it or recover it for you.",
                 long: "Everything is encrypted on this \(SettingsCopy.deviceWord) before it is sent, with a key Skjald does not have. Skjald cannot read your synced meetings, and cannot recover them if the key and your recovery code are both lost."),
            Part(id: "key", title: "Where the key lives",
                 short: "In your iCloud Keychain, which Apple encrypts end to end, and in your recovery code.",
                 long: "The key is kept in your iCloud Keychain, which Apple encrypts end to end, so your other Apple devices find it by themselves. A device without it asks for your recovery code instead. A copy of the key, locked with that code, is kept by Skjald Cloud so a new device can open your meetings; only the code unlocks it."),
            Part(id: "server", title: "What Skjald Cloud can see",
                 short: "That you have synced meetings, how many, and when. Not what is in them.",
                 long: "That you have an account, how many meetings you have synced and when they were made or changed, roughly how long each is (from its size), the names of your devices, and your IP address when a device connects. Not titles, text, tags or anything said in a meeting."),
            Part(id: "people", title: "Other people in a recording",
                 short: "A transcript includes what others said. It goes only to your own devices.",
                 long: "A transcript includes what other people said in the meeting. Sync carries it only to devices signed in to your account."),
            Part(id: "hours", title: "Your plan's hours",
                 short: "Synced meetings count toward your plan's hours. Over the limit, new meetings wait here; nothing is removed.",
                 long: "Synced meetings count toward your plan's hours, counted on this device. When they are used up, new meetings stay on this \(SettingsCopy.deviceWord) until there is room. Nothing is removed, here or in Skjald Cloud. A plan that ends pauses sync and removes nothing."),
            Part(id: "off", title: "Turning sync off",
                 short: "Meetings stay on this \(SettingsCopy.deviceWord) and on your other devices.",
                 long: "Meetings stay on this \(SettingsCopy.deviceWord), and your other devices keep theirs. Your synced copy stays in Skjald Cloud until you delete it, which is its own choice. Signing out stops sync and keeps every meeting."),
        ]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: compact ? 14 : 22) {
            ForEach(compact ? Array(parts.prefix(3)) : parts) { part in
                VStack(alignment: .leading, spacing: 6) {
                    Text(part.title.uppercased())
                        .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.pink)
                        .accessibilityAddTraits(.isHeader)
                    Text(compact ? part.short : part.long)
                        .font(Theme.body(compact ? 15 : 16)).lineSpacing(4).foregroundStyle(Theme.lede)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if compact {
                Text("More in Settings > Skjald Cloud > What syncs.")
                    .font(Theme.body(13)).foregroundStyle(Theme.dim)
            }
        }
    }
}

struct SyncExplainerPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "Sync keeps your meetings in step across your devices. It is off until you turn it on, and it is encrypted so that only your devices can read it.")
            SyncExplainerContent()
        }
    }
}

// MARK: Devices

/// Devices on the account: this one marked, the others with when they last synced, and a way to remove one. The core
/// cannot rename a device, so the name is the one each device gave itself.
struct SyncDevicesPage: View {
    @ObservedObject private var sync = SyncModel.shared
    @State private var devices: [SyncDeviceView]?
    @State private var message: String?
    @State private var confirming: SyncDeviceView?
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let devices {
                if devices.isEmpty {
                    SettingsIntro(text: "No devices are listed yet.")
                } else {
                    SettingsCard(title: "Devices on your account") {
                        ForEach(devices, id: \.id) { d in row(d) }
                    }
                }
            } else if message == nil {
                HStack(spacing: 10) { ProgressView().tint(Theme.cyan); Text("Loading\u{2026}").font(Theme.body(15)).foregroundStyle(Theme.muted) }
                    .accessibilityElement(children: .combine)
            }
            if let message {
                Text(message).font(Theme.body(14)).foregroundStyle(Theme.pink).fixedSize(horizontal: false, vertical: true).padding(.bottom, 12)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            SettingsNote(text: "Removing a device stops it syncing. Its meetings stay on it, and nothing already synced is deleted.")
        }
        .task { await load() }
        .settingsDialog(isPresented: confirming != nil) {
            if let d = confirming {
                SettingsConfirmDialog(
                    title: "Remove \(d.name.isEmpty ? "this device" : d.name)?",
                    body_: "It stops syncing with your account. Meetings on it stay on it, and nothing synced is deleted.",
                    confirmLabel: "Remove", keepLabel: "Keep",
                    onKeep: { confirming = nil }, onConfirm: { confirming = nil; Task { await revoke(d) } })
            }
        }
    }

    private func row(_ d: SyncDeviceView) -> some View {
        SettingsRow(title: d.name.isEmpty ? Self.platformName(d.platform) : d.name,
                    description: d.current ? "This \(SettingsCopy.deviceWord)" : Self.seen(d)) {
            if d.current {
                Text("THIS ONE").font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.cyan)
            } else {
                RowButton(title: "Remove", destructive: false, disabled: busy) { confirming = d }
                    .accessibilityLabel("Remove \(d.name.isEmpty ? Self.platformName(d.platform) : d.name)")
            }
        }
    }

    static func platformName(_ platform: String) -> String {
        switch platform {
        case "ios": return "iPhone"
        case "ipados": return "iPad"
        case "macos": return "Mac"
        case "windows": return "Windows computer"
        default: return "Device"
        }
    }

    private static func seen(_ d: SyncDeviceView) -> String {
        guard let date = d.lastSeenAt.flatMap(Formatting.date) else { return "Not seen yet" }
        return "Last seen \(SyncCopy.ago(date, now: Date()))"
    }

    private func load() async {
        do { devices = try await sync.loadDevices(); message = nil }
        catch let f as SyncModel.Failure { message = f.text; devices = devices ?? [] }
        catch { message = "Devices could not be loaded." }
    }

    private func revoke(_ d: SyncDeviceView) async {
        busy = true; defer { busy = false }
        do { try await sync.revoke(deviceId: d.id); await load() }
        catch let f as SyncModel.Failure { message = f.text }
        catch { message = "That device could not be removed." }
    }
}

// MARK: Recovery code

/// Settings > Skjald Cloud > Recovery code. Make a new one (the old one stops working; shown once), or enter one on a
/// device that needs it. A code is never kept anywhere the app can show it again.
struct SyncRecoveryPage: View {
    @ObservedObject private var sync = SyncModel.shared
    @State private var newCode: String?
    @State private var typedGroup = ""
    @State private var asking = false
    @State private var busy = false
    @State private var message: String?
    @State private var typedCode = ""
    @State private var entering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SettingsIntro(text: "The recovery code opens your synced meetings on a new device when no other device or iCloud Keychain can. Skjald cannot show it again or make the old one for you.")
            if sync.codeUnconfirmed && newCode == nil {
                Text("You made a recovery code and did not confirm you saved it. Make a new one to be sure. The old one stops working.")
                    .font(Theme.body(14)).foregroundStyle(Theme.pink).fixedSize(horizontal: false, vertical: true)
            }
            if let code = newCode {
                RecoveryCodeCard(code: code)
                Text("Shown once. Save it away from this \(SettingsCopy.deviceWord). The previous code no longer works.")
                    .font(Theme.body(13)).lineSpacing(3).foregroundStyle(Theme.dim)
                SettingsTextField(placeholder: "Type the first four characters", text: $typedGroup, mono: true, radius: 14, height: 48)
                RowButton(title: "I have saved it", disabled: !RecoveryCodeInput.confirmsSaved(typed: typedGroup, code: code)) {
                    SettingsHaptics.success()
                    sync.codeConfirmed()
                    newCode = nil; typedGroup = ""
                }
            } else {
                SettingsCard(bottom: 0) {
                    ButtonRow(title: "Make a new recovery code", description: "Shows it once. The old code stops working.",
                              actionLabel: busy ? "Making\u{2026}" : "Make", disabled: busy) { asking = true }
                    if sync.snapshot.paused == "needs_key" || sync.snapshot.needsKeyRecords > 0 {
                        ButtonRow(title: "Enter a recovery code", description: "This \(SettingsCopy.deviceWord) needs it to open your synced meetings.",
                                  actionLabel: "Enter") { entering = true }
                    }
                }
            }
            if entering { enterBlock }
            if let message {
                Text(message).font(Theme.body(14)).foregroundStyle(Theme.pink).fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
        .settingsDialog(isPresented: asking) {
            SettingsConfirmDialog(
                title: "Make a new recovery code?",
                body_: "The old code stops working at once. Save the new one before you leave this page: it is shown once.",
                confirmLabel: "Make new code", keepLabel: "Keep old",
                onKeep: { asking = false }, onConfirm: { asking = false; Task { await make() } })
        }
        .onDisappear { newCode = nil; typedGroup = ""; typedCode = "" }
    }

    private var enterBlock: some View {
        let feedback = RecoveryCodeInput.feedback(typedCode)
        let line = RecoveryCodeInput.message(feedback)
        return VStack(alignment: .leading, spacing: 10) {
            SettingsTextField(placeholder: "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX", text: Binding(
                get: { typedCode }, set: { typedCode = RecoveryCodeInput.grouped($0) }), mono: true, radius: 14, height: 50)
            if let line {
                Text(line.text).font(Theme.body(13.5)).foregroundStyle(line.good ? Theme.cyan : Theme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            RowButton(title: "Open my meetings", disabled: feedback != .valid || busy) { Task { await restore() } }
        }
    }

    private func make() async {
        busy = true; message = nil; defer { busy = false }
        do { newCode = try await sync.makeRecoveryCode() }
        catch let f as SyncModel.Failure { message = f.text }
        catch { message = "A new code could not be made." }
    }

    private func restore() async {
        busy = true; message = nil; defer { busy = false }
        do { try await sync.restore(code: typedCode); typedCode = ""; entering = false }
        catch let f as SyncModel.Failure { message = f.text }
        catch { message = "That code could not be used." }
    }
}

// MARK: Quiet line

/// Home's one quiet line about sync (not an alert). Empty unless the flag is on, sync is on and something is stuck.
struct SyncQuietLine: View {
    @ObservedObject private var sync = SyncModel.shared
    @EnvironmentObject private var router: AppRouter

    var body: some View {
        if SettingsFlags.sync, let line = sync.homeLine {
            Button { router.push(.settingsPage(SettingsPageKey.cloud.rawValue)) } label: {
                Text(line)
                    .font(Theme.body(13)).foregroundStyle(Theme.dim)
                    .lineLimit(2).multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .frame(minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(line)
            .accessibilityHint("Opens Skjald Cloud settings")
        }
    }
}
