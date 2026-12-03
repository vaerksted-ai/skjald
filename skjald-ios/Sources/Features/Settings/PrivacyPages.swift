import SwiftUI

// Settings > Privacy and its sub-pages (Remove a person, Processing record).
// Web: PrivacyPage.tsx, RetentionCards.tsx, RetentionDialogs.tsx, DeleteEverythingDialog.tsx, ErasePage.tsx,
// ProcessingRecordPage.tsx, privacy.ts, retention.ts.

extension Notification.Name {
    /// Posted after "Delete everything" finished: whatever list of meetings the app holds in memory is now wrong
    /// (the web reloads the window). Home listens and reloads.
    static let skjaldDataWiped = Notification.Name("skjald.dataWiped")
}

/// A destructive question that must be answered, drawn as the web's `RetentionDialogs.ConfirmDialog`: a centred 22 pt
/// glass card, Keep (outline) and the destructive button (pink, paper text).
struct RetentionConfirmDialog: View {
    let heading: String
    let message: String
    var confirmLabel = "Delete"
    let onKeep: () -> Void
    let onConfirm: () -> Void

    var body: some View {
        ZStack {
            Theme.scrim.ignoresSafeArea().onTapGesture(perform: onKeep)
            VStack(alignment: .leading, spacing: 0) {
                Text(heading).font(Theme.body(20, weight: .bold)).tracking(-0.5).foregroundStyle(Theme.foreground)
                    .fixedSize(horizontal: false, vertical: true)
                Text(message).font(Theme.body(14.5)).lineSpacing(3.5).foregroundStyle(Theme.lede)
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 10)
                HStack(spacing: 10) {
                    Button(action: onKeep) {
                        Text("Keep").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.dimmer, lineWidth: 1.5))
                    }
                    .settingsPress()
                    Button { SettingsHaptics.warning(); onConfirm() } label: {
                        Text(confirmLabel).font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.background)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .background(RoundedRectangle(cornerRadius: 13, style: .continuous).fill(Theme.pink))
                    }
                    .settingsPress()
                }
                .padding(.top, 20)
            }
            .padding(.horizontal, 20).padding(.top, 22).padding(.bottom, 18)
            .frame(maxWidth: 400)
            .settingsGlass(RoundedRectangle(cornerRadius: 22, style: .continuous), fill: Theme.glassSheet)
            .padding(.horizontal, 24)
        }
        .accessibilityAddTraits(.isModal)
    }
}

// MARK: Privacy
struct PrivacyPage: View {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = SettingsModel.shared

    @State private var storage: SettingsStorage?
    @State private var record: ProcessingRecord?
    @State private var retention: SettingsRetention?
    @State private var sessions: [TimelineSession] = []
    @State private var pending: PendingChange?
    @State private var freeing = false
    @State private var freed = false
    @State private var picking = false
    @State private var deleting = false
    @State private var forgetting = false
    @State private var remember: Bool?
    @State private var ownVoice: Bool?
    @State private var teaching = false

    private struct PendingChange { let audio: String?; let text: String?; let impact: RetentionImpact }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            statusCard
            if let retention { retentionCards(retention) }
            voicesCard
        }
        .task { await load() }
        .settingsDialog(isPresented: pending != nil) {
            if let change = pending {
                RetentionConfirmDialog(heading: SettingsCopy.impactHeading(change.impact), message: SettingsCopy.impactBody,
                                       onKeep: { pending = nil }) {
                    pending = nil
                    Task { await apply(audio: change.audio, text: change.text) }
                }
            }
        }
        .settingsDialog(isPresented: freeing) {
            RetentionConfirmDialog(heading: SettingsCopy.freeUpHeading, message: SettingsCopy.freeUpBody,
                                   onKeep: { freeing = false }) {
                freeing = false
                Task { await freeUp() }
            }
        }
        .settingsDialog(isPresented: picking) {
            if let retention { HoldPickerDialog(sessions: holdCandidates(retention), onHold: { id in
                picking = false
                Task { await setHold(id, true) }
            }, onClose: { picking = false }) }
        }
        .settingsDialog(isPresented: forgetting) {
            SettingsConfirmDialog(title: SettingsCopy.Voices.forgetConfirmTitle, body_: SettingsCopy.Voices.forgetConfirmBody,
                                  confirmLabel: SettingsCopy.Voices.forgetConfirmLabel,
                                  onKeep: { forgetting = false }) {
                forgetting = false
                Task { await forget() }
            }
        }
        .settingsDialog(isPresented: deleting) {
            DeleteEverythingDialog(onClose: { deleting = false })
        }
    }

    // MARK: Status card
    /// A glass card, a dot and one sentence. The dot is cyan while nothing leaves on its own and pink when the record says
    /// the transcript or the audio goes to a service.
    @ViewBuilder private var statusCard: some View {
        if let storage {
            let line = SettingsCopy.privacyStatusLine(sessions: storage.sessions, audioBytes: storage.audioBytes, record: record)
            HStack(alignment: .top, spacing: 12) {
                Circle().fill(line.leaves ? Theme.pink : Theme.cyan).frame(width: 8, height: 8)
                    .shadow(color: (line.leaves ? Theme.pink : Theme.cyan), radius: 5)
                    .padding(.top, 6).accessibilityHidden(true)
                Text(line.text).font(Theme.body(14.5)).lineSpacing(4).foregroundStyle(Theme.foreground)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 18).padding(.vertical, 16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .settingsGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .padding(.bottom, 24)
        }
    }

    // MARK: Retention
    @ViewBuilder private func retentionCards(_ view: SettingsRetention) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                SettingsEyebrow(text: "Keep audio for")
                SegmentedControl(label: "Keep audio for", options: SettingsCopy.retentionOptions, selection: view.audio) { audio in
                    Task { await choose(audio: audio, text: nil) }
                }
                if view.text == "keep" {
                    SettingsNote(text: "Transcripts and outcomes stay until you delete them.")
                } else {
                    // An older build could delete transcripts too. There is no control for it now, so say it plainly
                    // and offer the way back to the prototype's rule.
                    HStack(alignment: .top, spacing: 12) {
                        Text(SettingsCopy.textScheduleNotice(view.text))
                            .font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.pink)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        RowButton(title: "Keep transcripts") { Task { await apply(audio: nil, text: "keep") } }
                    }
                    .padding(.top, 12)
                }
                SettingsNote(text: SettingsCopy.nextLine(audio: view.audio, text: view.text, nextCount: view.nextCount, nextDate: view.nextDate), top: 8)
            }
            .padding(.bottom, 24)

            SettingsCard(bottom: 24) {
                if SettingsFlags.privacyTools {
                    ValueRow(title: "Someone asked to be removed", description: "Take a person out of every meeting") {
                        router.push(.settingsPage(SettingsPageKey.erase.rawValue))
                    }
                    ValueRow(title: "Processing record", description: "What was recorded, when, who was told") {
                        router.push(.settingsPage(SettingsPageKey.record.rawValue))
                    }
                }
                Button { deleting = true } label: {
                    Text("Delete everything").rowTitleStyle(color: Theme.pink)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 15).frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .padding(.top, 8)

            SettingsCard(title: "Recordings") {
                SwitchRow(title: "Delete audio after the outcome", description: "Keeps the text, drops the recording.",
                          isOn: Binding(get: { view.deleteAudioAfterOutcome }, set: { on in
                    Task { await applyAfterOutcome(on) }
                }))
                if freed || (storage?.audioBytes ?? 0) > 0 {
                    ButtonRow(title: "Storage", description: storage.map(SettingsCopy.storageLine),
                              actionLabel: freed ? "Audio cleared" : "Free up", disabled: freed) { freeing = true }
                } else {
                    ValueRow(title: "Storage", description: storage.map(SettingsCopy.storageLine))
                }
            }

            let candidates = holdCandidates(view)
            SettingsCard(title: "On hold · never auto-deleted",
                         description: "A hold survives the schedule, a wipe and a restore. Use it when a session is evidence.") {
                ForEach(view.holds, id: \.id) { hold in
                    ButtonRow(title: hold.title, description: SettingsCopy.holdDescription(hold),
                              actionLabel: hold.heldAt != nil ? "Lift hold" : "Hold") {
                        Task { await setHold(hold.id, hold.heldAt == nil) }
                    }
                }
                if view.holds.isEmpty && candidates.isEmpty { ValueRow(title: "Nothing is on hold") }
                if !candidates.isEmpty {
                    ButtonRow(title: "Hold a session", description: "Pick one that the schedule must never delete.",
                              actionLabel: "Choose") { picking = true }
                }
            }
        }
    }

    /// Sessions that could be put on hold and are not already in the list, newest first.
    private func holdCandidates(_ view: SettingsRetention) -> [TimelineSession] {
        let shown = Set(view.holds.map { $0.id })
        return sessions.filter { !shown.contains($0.id) }.sorted {
            (SettingsCopy.parseDate($0.startedAt) ?? .distantPast) > (SettingsCopy.parseDate($1.startedAt) ?? .distantPast)
        }
    }

    // MARK: Voices
    private var voicesCard: some View {
        SettingsCard(title: SettingsCopy.Voices.title) {
            SwitchRow(
                title: SettingsCopy.Voices.rememberTitle,
                description: remember == false ? SettingsCopy.Voices.rememberOff : SettingsCopy.Voices.rememberOn(),
                isOn: Binding(get: { remember ?? true }, set: { changeRemember($0) }),
                disabled: remember == nil
            )
            ButtonRow(title: OwnVoiceCopy.settingsTitle,
                      description: ownVoice == true ? OwnVoiceCopy.settingsOn : OwnVoiceCopy.settingsOff,
                      actionLabel: ownVoice == true ? OwnVoiceCopy.settingsRedo : OwnVoiceCopy.settingsAction) { teaching.toggle() }
            if teaching {
                OwnVoiceRecorder(core: { try await model.core() }, onDone: { ownVoice = true })
                    .padding(.vertical, 12)
            }
            if ownVoice == true {
                ButtonRow(title: OwnVoiceCopy.removeTitle, description: OwnVoiceCopy.removeDescription,
                          actionLabel: OwnVoiceCopy.remove, destructive: true) { Task { await removeOwnVoice() } }
            }
            ButtonRow(title: SettingsCopy.Voices.forgetTitle, description: SettingsCopy.Voices.forgetDescription,
                      actionLabel: SettingsCopy.Voices.forgetAction, destructive: true) { forgetting = true }
        }
    }

    // MARK: Actions
    private func load() async {
        guard let core = try? await model.core() else { return }
        remember = core.rememberVoices()
        ownVoice = try? await core.ownVoiceKnown()
        async let r = try? core.retention()
        async let s = try? core.storageSummary()
        async let t = try? core.timeline()
        async let rec = try? core.processingRecord(facts: SettingsDevice.facts())
        retention = await r
        storage = await s
        sessions = await t ?? []
        record = await rec
    }

    private func reloadStorage() async {
        storage = try? await model.core().storageSummary()
    }

    private func apply(audio: String?, text: String?) async {
        do {
            retention = try await model.core().setRetention(audio: audio, text: text, deleteAudioAfterOutcome: nil)
            await reloadStorage()
            SettingsHaptics.success()
        } catch { model.show(model.message(error)) }
    }

    private func applyAfterOutcome(_ on: Bool) async {
        do { retention = try await model.core().setRetention(audio: nil, text: nil, deleteAudioAfterOutcome: on) }
        catch { model.show(model.message(error)) }
    }

    /// A shorter schedule deletes right away; say what, and ask, before it does.
    private func choose(audio: String?, text: String?) async {
        do {
            let impact = try await model.core().previewRetention(audio: audio, text: text)
            if SettingsCopy.hasImpact(impact) { pending = PendingChange(audio: audio, text: text, impact: impact) }
            else { await apply(audio: audio, text: text) }
        } catch { model.show(model.message(error)) }
    }

    private func setHold(_ id: String, _ held: Bool) async {
        do { try await model.core().setHold(meetingId: id, held: held) } catch { model.show(model.message(error)) }
        await load()
    }

    private func freeUp() async {
        do { _ = try await model.core().freeUpAudio(); freed = true } catch { model.show(model.message(error)) }
        await load()
    }

    private func changeRemember(_ next: Bool) {
        let previous = remember
        remember = next
        Task {
            do { try await model.core().setRememberVoices(on: next) }
            catch {
                remember = previous
                model.show("Could not change this setting: \(model.message(error))")
            }
        }
    }

    private func removeOwnVoice() async {
        do { try await model.core().ownVoiceForget(); ownVoice = false; teaching = false }
        catch { model.show("Could not remove your voice: \(model.message(error))") }
    }

    private func forget() async {
        do {
            let n = try await model.core().forgetVoicePrints()
            model.show(SettingsCopy.Voices.done(n))
            SettingsHaptics.success()
        } catch { model.show("Could not forget the voice prints: \(model.message(error))") }
    }
}

/// Pick a session to put on hold, from the sessions that are not already listed.
struct HoldPickerDialog: View {
    let sessions: [TimelineSession]
    let onHold: (String) -> Void
    let onClose: () -> Void

    var body: some View {
        ZStack {
            Theme.scrim.ignoresSafeArea().onTapGesture(perform: onClose)
            VStack(alignment: .leading, spacing: 0) {
                Text("Hold a session").font(Theme.body(20, weight: .bold)).tracking(-0.5).foregroundStyle(Theme.foreground)
                Text("The schedule will never delete a session on hold.")
                    .font(Theme.body(14.5)).lineSpacing(3.5).foregroundStyle(Theme.lede).padding(.top, 10)
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(Array(sessions.enumerated()), id: \.element.id) { index, s in
                            if index > 0 { SettingsRule() }
                            Button { onHold(s.id) } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(s.title).font(Theme.body(14.5, weight: .semibold)).foregroundStyle(Theme.foreground).lineLimit(1)
                                    Text(SettingsCopy.longDay(s.startedAt).uppercased())
                                        .font(Theme.mono(12)).tracking(0.72).foregroundStyle(Theme.muted)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 8).padding(.vertical, 10).frame(minHeight: 44)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(.horizontal, -8).padding(.top, 12)
                Button(action: onClose) {
                    Text("Cancel").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.dimmer, lineWidth: 1.5))
                }
                .settingsPress().padding(.top, 16)
            }
            .padding(.horizontal, 20).padding(.top, 22).padding(.bottom, 18)
            .frame(maxWidth: 400, maxHeight: min(560, UIScreen.main.bounds.height - 96))
            .settingsGlass(RoundedRectangle(cornerRadius: 22, style: .continuous), fill: Theme.glassSheet)
            .padding(.horizontal, 24)
        }
        .accessibilityAddTraits(.isModal)
    }
}

// MARK: Delete everything
/// "Delete everything", in two steps (the row exists, and it must not be one tap). First what will go and what will not;
/// then the phrase typed out. The core checks the phrase again, so a button that is enabled by mistake still deletes
/// nothing. It works session by session and reports `wipe-progress`; when it is over it says what was deleted, what was
/// kept on legal hold and which folders could not be emptied.
struct DeleteEverythingDialog: View {
    let onClose: () -> Void

    private enum Step { case ask, type, working, done }

    @ObservedObject private var model = SettingsModel.shared
    @State private var step: Step = .ask
    @State private var typed = ""
    @State private var progress: (done: Int, total: Int)?
    @State private var report: WipeReport?
    @State private var error: String?

    var body: some View {
        SettingsDialogCard(title: step == .done ? "Deleted." : "Delete everything?", description: description,
                           onDismiss: { if step != .working { close() } }) {
            switch step {
            case .ask:
                HStack(spacing: 10) {
                    Spacer(minLength: 0)
                    RowButton(title: "Keep", action: onClose)
                    RowButton(title: "Continue", destructive: true) { step = .type }
                }
            case .type:
                SettingsTextField(placeholder: SettingsCopy.deleteEverythingPhrase, text: $typed, radius: 14, height: 44) {
                    Task { await run() }
                }
                .padding(.bottom, 16)
                if let error {
                    Text(error).font(Theme.body(13)).foregroundStyle(Theme.pink).padding(.bottom, 12)
                }
                HStack(spacing: 10) {
                    Spacer(minLength: 0)
                    RowButton(title: "Keep", action: onClose)
                    RowButton(title: "Delete everything", destructive: true, disabled: !SettingsCopy.phraseMatches(typed)) {
                        Task { await run() }
                    }
                }
            case .working:
                let fraction = progress.map { SettingsCopy.progressFraction(done: $0.done, total: $0.total) } ?? 0
                VStack(alignment: .leading, spacing: 8) {
                    SettingsMeter(fraction: fraction, fill: AnyShapeStyle(Theme.pink))
                    Text((progress.map { SettingsCopy.progressLine(done: $0.done, total: $0.total) } ?? "Starting").uppercased())
                        .font(Theme.mono(12)).tracking(1.68).foregroundStyle(Theme.dim)
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Deleting")
            case .done:
                HStack { Spacer(minLength: 0); RowButton(title: "Done") { close() } }
            }
        }
        .task {
            for await event in CoreEvents.shared.stream() where event.name == "wipe-progress" {
                if let p = event.decode(WipeProgressPayload.self) { progress = (p.done, p.total) }
            }
        }
    }

    private struct WipeProgressPayload: Decodable { let done: Int; let total: Int }

    private var description: String? {
        switch step {
        case .ask: return SettingsCopy.deleteEverythingBody()
        case .type: return "To go on, type \(SettingsCopy.deleteEverythingPhrase) below."
        case .working: return "Deleting. Keep Skjald open until it is done."
        case .done: return report.map(SettingsCopy.wipeSummary)
        }
    }

    private func close() {
        if step == .done { NotificationCenter.default.post(name: .skjaldDataWiped, object: nil) }
        onClose()
    }

    private func run() async {
        guard SettingsCopy.phraseMatches(typed) else { return }
        if SettingsHooks.isRecording() {
            error = "Stop the recording first."
            return
        }
        step = .working
        error = nil
        do {
            report = try await model.core().deleteEverything(confirmation: typed)
            step = .done
            SettingsHaptics.success()
        } catch {
            self.error = model.message(error)
            step = .type
        }
    }
}

// MARK: Remove a person
/// Settings > Privacy > Remove a person ("Someone asked to be removed"). Pick who asked: a chip for each voice that has a
/// name, with the number of meetings it is in, or "Someone else" to type a name. Then how far to go (three modes, a radio
/// each), and a pink button that says what will happen to how many meetings. The name is searched as it is chosen; nothing
/// changes until the confirmation is answered. The name lives only in this view's state: it is cleared when the request is
/// done, is never logged and never leaves the device. A receipt keeps counts and dates.
struct ErasePage: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var voices: [SettingsVoice]?
    @State private var chosen = "other"
    @State private var name = ""
    @State private var search: (query: String, result: ErasureSearch)?
    @State private var mode = "replace"
    @State private var confirming = false
    @State private var progress: (done: Int, total: Int)?
    @State private var done: ErasureReceipt?
    @State private var receipts: [ErasureReceipt] = []
    @State private var searchTask: Task<Void, Never>?

    private let meId = "speaker-me"
    private var trimmed: String { name.trimmingCharacters(in: .whitespaces) }
    private var applying: Bool { progress != nil }
    private var people: [SettingsVoice] {
        (voices ?? []).filter { $0.named && $0.id != meId && $0.name.trimmingCharacters(in: .whitespaces).count >= SettingsCopy.eraseMinLength }
    }
    /// Numbers count only for the text that is in play now.
    private var current: ErasureSearch? { search.flatMap { $0.query == trimmed ? $0.result : nil } }
    private var counts: SettingsCopy.ErasureCounts { SettingsCopy.erasureCounts(current) }

    var body: some View {
        let modes = SettingsCopy.erasureModes(matched: counts.matched)
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "Pick who asked, then how far to go. Nothing here can be undone.")

            FlowLayout(spacing: 8) {
                ForEach(people, id: \.id) { voice in
                    chip(chosen == voice.id, dashed: false) {
                        Text(voice.name) + Text(" · \(voice.sessions)").font(Theme.body(14)).foregroundColor(Theme.dim)
                    } action: { pick(voice.id, voice.name) }
                }
                chip(chosen == "other", dashed: true) {
                    Text(people.isEmpty ? "A name" : "Someone else")
                } action: { pick("other", "") }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Who asked")

            if chosen == "other" {
                SettingsTextField(placeholder: "Their name", text: Binding(get: { name }, set: { name = $0; done = nil; scheduleSearch() }),
                                  radius: 14, height: 44)
                    .disabled(applying).opacity(applying ? 0.5 : 1).padding(.top, 12)
            }
            Text(resultLine).font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 10)

            // How far to go.
            VStack(spacing: 0) {
                SettingsRule()
                _VariadicRows {
                    ForEach(modes, id: \.mode) { option in
                        Button { mode = option.mode; done = nil; SettingsHaptics.select() } label: {
                            HStack(alignment: .top, spacing: 14) {
                                RadioDot(on: mode == option.mode).padding(.top, 2)
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(option.label).rowTitleStyle()
                                    Text(option.description).font(Theme.body(13.5)).lineSpacing(3.5).foregroundStyle(Theme.muted)
                                        .padding(.top, 3).multilineTextAlignment(.leading)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .padding(.vertical, 15).frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(applying)
                        .accessibilityAddTraits(mode == option.mode ? .isSelected : [])
                    }
                }
                SettingsRule()
            }
            .padding(.top, 24)

            if counts.matched > 0 { SettingsNote(text: SettingsCopy.heldSentence(counts.held)) }

            Group {
                if let progress {
                    SettingsCard {
                        SettingsRow(title: "Working", control: { RowValue(text: SettingsCopy.progressLine(done: progress.done, total: progress.total)) },
                                    below: { SettingsMeter(fraction: SettingsCopy.progressFraction(done: progress.done, total: progress.total)).padding(.top, 10) })
                    }
                } else if let done {
                    SettingsCard {
                        SettingsRow(title: "Done", description: SettingsCopy.receiptSentence(done)) {
                            HStack(spacing: 6) {
                                Image(systemName: "checkmark").font(.system(size: 13, weight: .bold))
                                Text("Receipt saved").font(Theme.body(13, weight: .semibold))
                            }
                            .foregroundStyle(Theme.lede).frame(minHeight: 44)
                        }
                    }
                } else {
                    let canApply = current != nil && SettingsCopy.canApplyErasure(counts)
                    Button { confirming = true } label: {
                        Text(SettingsCopy.applyLabel(mode: mode, counts: counts))
                            .font(Theme.body(16, weight: .semibold)).foregroundStyle(Color.white)
                            .frame(maxWidth: .infinity).frame(minHeight: 54)
                            .background(Capsule().fill(Theme.pink))
                    }
                    .settingsPress().disabled(!canApply).opacity(canApply ? 1 : 0.4)
                }
            }
            .padding(.top, 24)
            Text(SettingsCopy.eraseApplyNote).font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.dim)
                .multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.top, 12)

            if !receipts.isEmpty {
                SettingsCard(title: "Receipts",
                             description: "What was done and when. A receipt keeps counts and dates, never the name that was searched.") {
                    ForEach(receipts, id: \.id) { receipt in
                        let skipped = SettingsCopy.receiptSkippedLine(receipt)
                        SettingsRow(title: SettingsCopy.receiptTitle(receipt.mode),
                                    description: [SettingsCopy.receiptSentence(receipt), skipped].compactMap { $0 }.joined(separator: "\n")) {
                            Text(SettingsCopy.receiptWhen(receipt.appliedAt)).font(Theme.mono(12)).foregroundStyle(Theme.dim)
                        }
                    }
                }
                .padding(.top, 32)
            }
        }
        .task { await load() }
        .task {
            for await event in CoreEvents.shared.stream() where event.name == "erasure-progress" {
                if let p = event.decode(ProgressPayload.self), progress != nil { progress = (p.done, p.total) }
            }
        }
        .settingsDialog(isPresented: confirming && current != nil) {
            if let search, current != nil {
                let copy = SettingsCopy.erasureConfirmCopy(mode: mode, name: search.query, counts: counts)
                RetentionConfirmDialog(heading: copy.heading, message: copy.body, confirmLabel: copy.confirmLabel,
                                       onKeep: { confirming = false }) {
                    confirming = false
                    Task { await apply() }
                }
            }
        }
    }

    private struct ProgressPayload: Decodable { let done: Int; let total: Int }

    private var resultLine: String {
        if trimmed.isEmpty { return SettingsCopy.eraseHint }
        if trimmed.count < SettingsCopy.eraseMinLength { return SettingsCopy.eraseTooShort }
        if let current { return SettingsCopy.searchResultLine(current) }
        return "Searching…"
    }

    private func chip(_ on: Bool, dashed: Bool, @ViewBuilder label: () -> Text, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            label().font(Theme.body(14, weight: .semibold)).foregroundStyle(dashed && !on ? Theme.cyan : Theme.foreground)
                .padding(.horizontal, 14).padding(.vertical, 9)
                .background(Capsule().fill(on ? Theme.pinkFill2 : (dashed ? Color.clear : Theme.glass)))
                .overlay(Capsule().strokeBorder(on ? Theme.pink : Theme.glassEdge,
                                                style: StrokeStyle(lineWidth: 0.5, dash: dashed && !on ? [3, 3] : [])))
                .contentShape(Capsule().inset(by: -5))
        }
        .settingsPress().disabled(applying)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func pick(_ id: String, _ voiceName: String) {
        chosen = id
        name = voiceName
        done = nil
        scheduleSearch()
    }

    private func load() async {
        guard let core = try? await model.core() else { return }
        receipts = (try? await core.erasureReceipts()) ?? []
        let list = (try? await core.settingsVoices()) ?? []
        voices = list
        // Nobody is named yet: the only way in is a typed name.
        if !list.contains(where: { $0.named && $0.id != meId }) { chosen = "other" }
    }

    /// A search waits this long after the last keystroke, so a name is not looked up letter by letter.
    private func scheduleSearch() {
        searchTask?.cancel()
        let text = trimmed
        if text.count < SettingsCopy.eraseMinLength { search = nil; return }
        searchTask = Task {
            try? await Task.sleep(nanoseconds: 300_000_000)
            if Task.isCancelled { return }
            do {
                let result = try await model.core().erasureSearch(query: text)
                if !Task.isCancelled { search = (text, result) }
            } catch {
                if !Task.isCancelled { model.show("The search could not run.") }
            }
        }
    }

    private func apply() async {
        guard let search, current != nil else { return }
        progress = (0, counts.sessions)
        defer { progress = nil }
        do {
            let core = try await model.core()
            let run = try await core.erasureApply(query: search.query, mode: mode)
            var receipt = run.receipt
            // Outcomes that had content removed were blanked; write them again now.
            if !run.rewriteOutcomes.isEmpty {
                var queued: UInt64 = 0, blanked: UInt64 = 0
                for id in run.rewriteOutcomes {
                    do { try await SettingsHooks.writeOutcome(id); queued += 1 } catch { blanked += 1 }
                }
                receipt = try await core.finishErasure(receiptId: run.receipt.id, outcomesQueued: queued, outcomesBlanked: blanked)
            }
            done = receipt
            // The request is over: the name is not needed, so it is not kept.
            name = ""
            chosen = "other"
            self.search = nil
            SettingsHaptics.success()
            receipts = (try? await core.erasureReceipts()) ?? []
            voices = try? await core.settingsVoices()
        } catch {
            // Shown, not logged. The core's messages carry counts, never the name.
            model.show(model.message(error))
            receipts = (try? await model.core().erasureReceipts()) ?? receipts
        }
    }
}

// MARK: Processing record
/// Settings > Privacy > Processing record. The top card is what a record of processing asks for, written from what this
/// device really does: the transcription and outcome models, the retention schedule, every destination that can receive a
/// session. The card below it is the audit trail of one session, newest session first; it holds facts about what happened,
/// never what was said.
struct ProcessingRecordPage: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var record: ProcessingRecord?
    @State private var sessions: [TimelineSession]?
    @State private var sessionId: String?
    @State private var events: [AuditEvent]?
    @State private var picking = false

    private var session: TimelineSession? { sessions?.first { $0.id == sessionId } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let record {
                SettingsCard(title: "Processing record",
                             description: "The facts a record of processing asks for, filled in for you as the controller.") {
                    ForEach(SettingsCopy.processingRecordRows(record), id: \.title) { row in
                        SettingsRow(title: row.title, description: row.description)
                    }
                }
            }
            if let sessions, !sessions.isEmpty {
                SettingsCard(title: session.map { "Audit trail · \($0.title)" } ?? "Audit trail") {
                    ValueRow(title: "Session", value: session?.title) { picking = true }
                    if let events, let first = events.first {
                        ForEach(Array(events.enumerated()), id: \.offset) { _, event in
                            SettingsRow(title: SettingsCopy.auditSentence(event)) {
                                Text(SettingsCopy.auditTime(event.at, first: first.at))
                                    .font(Theme.mono(12)).foregroundStyle(Theme.muted).padding(.top, 1)
                            }
                        }
                    }
                }
            }
        }
        .task { await load() }
        .task(id: sessionId) {
            await loadTrail()
            await loadSessionRecord()
        }
        .settingsDialog(isPresented: picking) {
            SettingsOptionDialog(
                title: "Audit trail for",
                options: (sessions ?? []).map { (value: $0.id, label: $0.title) },
                selected: sessionId.map { [$0] } ?? [],
                notes: Dictionary(uniqueKeysWithValues: (sessions ?? []).map { ($0.id, SettingsCopy.sessionOptionNote($0.startedAt)) }),
                onChange: { sessionId = $0 },
                onClose: { picking = false }
            )
        }
    }

    private func load() async {
        guard let core = try? await model.core() else { return }
        do { record = try await core.processingRecord(facts: SettingsDevice.facts()) }
        catch { model.show("Could not read the processing record.") }
        let list = ((try? await core.timeline()) ?? []).sorted {
            (SettingsCopy.parseDate($0.startedAt) ?? .distantPast) > (SettingsCopy.parseDate($1.startedAt) ?? .distantPast)
        }
        sessions = list
        sessionId = list.first?.id
    }

    /// The record for the session picked: its transcription names the engine(s) and language that actually read it (a Danish
    /// meeting by hviske, an English one by Whisper), not only the device-wide setting. A session from before this was stored
    /// shows the device-wide record.
    private func loadSessionRecord() async {
        guard let sessionId, let core = try? await model.core() else { return }
        if let next = try? await core.processingRecordForSession(meetingId: sessionId, facts: SettingsDevice.facts()), sessionId == self.sessionId {
            record = next
        }
    }

    private func loadTrail() async {
        guard let sessionId else { return }
        events = nil
        do {
            let trail = try await model.core().auditTrail(meetingId: sessionId)
            if sessionId == self.sessionId { events = trail }
        } catch { model.show("Could not read the audit trail.") }
    }
}
