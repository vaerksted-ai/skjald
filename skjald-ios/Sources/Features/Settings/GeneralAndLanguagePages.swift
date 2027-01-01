import SwiftUI

// Settings > General and its Language sub-page.
// Web: components/settings/pages/GeneralPage.tsx, LanguagePage.tsx, OptionDialog.tsx, ios/settings/IosSpeakersScreen.tsx.

// MARK: General
/// Language (opens its page) and the Announce switch: the Recording page. The desktop-only cards (Open at login, Dock,
/// menu bar) do not exist on a phone. The theme moved to Appearance.
struct GeneralPage: View {
    @EnvironmentObject private var router: AppRouter
    @ObservedObject private var model = SettingsModel.shared
    @State private var pinned: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsCard(bottom: 12) {
                ValueRow(title: "Language", value: SettingsCopy.languageValue(pinned)) {
                    router.push(.settingsPage(SettingsPageKey.language.rawValue))
                }
                AnnounceRow()
                ProfessionalUseRow()
            }
            SettingsNote(text: "Off, Record starts at once and no announcement is shown.", top: 0)
                .padding(.bottom, 24)
        }
        .task {
            guard let core = try? await model.core() else { return }
            pinned = core.outcomeLanguage()
        }
        .onAppear { Task { if let core = try? await model.core() { pinned = core.outcomeLanguage() } } }
    }
}

// MARK: Appearance
/// System, Dark or Light (saved by the core as `theme`, applied at once).
struct AppearancePage: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var theme = "system"

    private let appearance: [(value: String, label: String)] = [("system", "System"), ("dark", "Dark"), ("light", "Light")]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsCard(title: "Theme") {
                SegmentedControl(label: "Theme", options: appearance, selection: theme) { next in
                    let previous = theme
                    theme = next
                    SettingsTheme.apply(next)
                    Task {
                        do {
                            let core = try await model.core()
                            theme = try core.setThemePreference(theme: next)
                            model.themePreference = theme
                        } catch {
                            theme = previous
                            SettingsTheme.apply(previous)
                            model.show("Could not change the theme")
                        }
                    }
                }
                .padding(.vertical, 15)
            }
        }
        .task {
            guard let core = try? await model.core() else { return }
            theme = core.themePreference()
        }
    }
}

// MARK: Calendar and reminders
/// The calendars Skjald reads, then the reminder before a meeting: one page, because a reminder needs a calendar.
struct CalendarAndRemindersPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            MeetingsPage()
            SettingsEyebrow(text: "Reminders", color: Theme.dim)
            NotificationsPage()
        }
    }
}

// MARK: About
/// The version, the terms and the privacy policy, together at the bottom of Settings.
struct AboutPage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(SettingsDevice.versionLine)
                .font(Theme.body(15)).foregroundStyle(Theme.foreground)
            Text("Meetings stay on this \(SettingsCopy.deviceWord) unless you choose Skjald Cloud for them.")
                .font(Theme.body(13.5)).lineSpacing(3).foregroundStyle(Theme.muted)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 0) {
                Link("Terms of Use", destination: SettingsCopy.termsURL).frame(minHeight: 44, alignment: .leading)
                Link("Privacy Policy", destination: SettingsCopy.privacyURL).frame(minHeight: 44, alignment: .leading)
            }
            .font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.cyan)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.bottom, 24)
    }
}

/// The "Announce before recording" switch. `nil` until the core has answered, so the switch shows disabled instead of a
/// guess; a failed write puts it back and says so.
struct AnnounceRow: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var announce: Bool?

    var body: some View {
        SwitchRow(
            title: "Announce before recording",
            description: "Shows the announcement and, in strict jurisdictions, asks each participant to agree.",
            isOn: Binding(get: { announce ?? true }, set: { next in change(next) }),
            disabled: announce == nil
        )
        .task {
            if let core = try? await model.core() { announce = await core.announceBeforeRecording() }
        }
    }

    private func change(_ next: Bool) {
        let previous = announce
        announce = next
        Task {
            do {
                let core = try await model.core()
                announce = try await core.setAnnounceBeforeRecording(enabled: next)
            } catch {
                announce = previous
                model.show("Could not change the announcement setting")
            }
        }
    }
}

/// The "Professional use" switch, off by default. On, every meeting can be filed under a person or case and carries a Draft or
/// Reviewed mark, and Send asks once if the write-up is still a draft. Off, none of that shows anywhere. Nothing it adds leaves the
/// device. Same shape as `AnnounceRow`: disabled until the core has answered, and a failed write puts it back.
struct ProfessionalUseRow: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var on: Bool?

    var body: some View {
        SwitchRow(
            title: "Professional use",
            description: "File each meeting under a person or case, and mark the write-up as reviewed before it is sent.",
            isOn: Binding(get: { on ?? false }, set: { next in change(next) }),
            disabled: on == nil
        )
        .task {
            if let core = try? await model.core() { on = await core.professionalUse() }
        }
    }

    private func change(_ next: Bool) {
        let previous = on
        on = next
        Task {
            do {
                let core = try await model.core()
                on = try await core.setProfessionalUse(on: next)
            } catch {
                on = previous
                model.show("Could not change the professional use setting")
            }
        }
    }
}

// MARK: Language
private enum WordDialog: Equatable {
    case add
    case edit(VocabularyTerm)

    static func == (a: WordDialog, b: WordDialog) -> Bool {
        switch (a, b) {
        case (.add, .add): return true
        case (.edit(let x), .edit(let y)): return x.id == y.id
        default: return false
        }
    }
}

/// Settings > Language: the language spoken in meetings, the language the outcome is written in, and the words it should
/// know. (Speakers have their own row, Settings > Speakers.)
struct LanguagePage: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var spoken = "auto"
    @State private var pinned: String?
    @State private var pickingOther = false
    @State private var terms: [VocabularyTerm]?
    @State private var loadFailed = false
    @State private var autoAdd: Bool?
    @State private var dialog: WordDialog?
    @State private var draft = ""
    /// "Use hviske for Danish": the switch appears once its model is on this device; before that, a design partner can
    /// download it (the engine must be in this build). On by default once installed.
    @State private var hviskeModel: String?
    @State private var hviskeOn = false
    @State private var hviskeBusy = false
    @State private var hviskeEngine = false
    @StateObject private var hviskeDownload = HviskeDownloadModel()

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsIntro(text: "Pick the language you speak in meetings and the one the outcome is written in.")

            SettingsCard(title: "Spoken in") {
                RadioListRows(
                    label: "Spoken in",
                    options: SettingsCopy.meetingLanguages.map { (value: $0.id, label: $0.label, description: Optional($0.sub)) },
                    selection: SettingsCopy.meetingLanguages.contains { $0.id == spoken } ? spoken : nil
                ) { id in
                    spoken = id
                    Task {
                        do { try await model.core().setSpokenLanguage(language: id) }
                        catch { model.show("Could not change the language") }
                    }
                }
                SettingsNote(text: "Auto-detect can mistake a short line for another language. If you mostly speak one, pick it. You can still change it for one meeting from the recording screen.", top: 0)
                    .padding(.vertical, 12)
            }

            if hviskeModel != nil { hviskeCard.padding(.top, 8) } else if hviskeEngine { hviskeDownloadCard.padding(.top, 8) }
            outcomeCard.padding(.top, 8)
            wordsCard.padding(.top, 8)

            SettingsCard {
                SwitchRow(
                    title: "Learn the words I correct",
                    description: "When you correct a dictated word, remember it to improve future transcriptions.",
                    isOn: Binding(get: { autoAdd ?? true }, set: { changeAutoAdd($0) }),
                    disabled: autoAdd == nil
                )
            }

        }
        .task { await load() }
        .task { await hviskeDownload.listen() }
        .settingsDialog(isPresented: pickingOther) { languageDialog }
        .settingsDialog(isPresented: dialog != nil) { wordDialog }
    }

    // MARK: Danish speech recognition
    /// Hviske (syv.ai) reads Danish only. Its weights are CC BY-NC, cleared for the design partners and nobody else,
    /// so they come from the Skjald Cloud service (allow-listed accounts) and never from a public address.
    private var hviskeCard: some View {
        SettingsCard(title: "Danish") {
            SwitchRow(
                title: "Use hviske for Danish",
                description: "Danish meetings use hviske; other languages use Whisper. Hviske, a model made for Danish, is on this device. Its licence covers design partners only.",
                isOn: Binding(get: { hviskeOn }, set: { changeHviske($0) }),
                disabled: hviskeBusy
            )
        }
    }

    /// Before the model is on the device: what it is, and the download.
    private var hviskeDownloadCard: some View {
        SettingsCard(title: "Danish") {
            VStack(alignment: .leading, spacing: 12) {
                Text("Hviske, a model made for Danish by syv.ai, reads Danish far better than the general models. It is for design partners (\(HviskeDownloadLogic.sizeLabel)), needs your Skjald Cloud sign-in, and is best downloaded on Wi-Fi.")
                    .font(Theme.body(13)).lineSpacing(3.5).foregroundStyle(Theme.muted)
                if hviskeDownload.downloading {
                    ProgressView(value: Double(hviskeDownload.percent), total: 100).tint(Theme.cyan)
                    HStack {
                        Text(HviskeDownloadLogic.progressLabel(hviskeDownload.percent)).font(Theme.mono(12)).foregroundStyle(Theme.dim)
                        Spacer()
                        Button("Cancel") { Task { if let core = try? await model.core() { hviskeDownload.cancel(core: core) } } }
                            .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.cyan).frame(minHeight: 44)
                    }
                } else {
                    Button { startHviskeDownload() } label: {
                        Text("Download the Danish model")
                            .font(Theme.body(15, weight: .semibold)).foregroundStyle(Color.white)
                            .padding(.horizontal, 22).frame(minHeight: 44)
                            .background(Capsule().fill(Theme.sunsetDeep))
                    }
                    .disabled(!HviskeDownloadLogic.canStart(engineInBuild: hviskeEngine, installed: hviskeModel != nil, downloading: hviskeDownload.downloading))
                }
                if let message = hviskeDownload.message {
                    Text(message).font(Theme.body(14)).foregroundStyle(Theme.pink).accessibilityAddTraits(.updatesFrequently)
                }
            }
            .padding(.vertical, 12)
        }
    }

    private func startHviskeDownload() {
        Task {
            guard let core = try? await model.core() else { return }
            await hviskeDownload.start(core: core) { await load() }
        }
    }

    private func changeHviske(_ on: Bool) {
        guard hviskeModel != nil, !hviskeBusy else { return }
        let previous = hviskeOn
        hviskeOn = on
        hviskeBusy = true
        Task {
            do {
                let core = try await model.core()
                // Only the Danish meetings change engine; the language above and the chosen Whisper model are untouched.
                try await core.enginesSetHviskeForDanish(on: on)
            } catch {
                hviskeOn = previous
                model.show("The speech engine could not be changed: \(model.message(error))")
            }
            hviskeBusy = false
        }
    }

    // MARK: Outcome language
    private var outcomeCard: some View {
        let chips = SettingsCopy.outcomeChips(pinned: pinned)
        return SettingsCard(title: "Outcome written in") {
            RadioListRows(
                label: "Outcome written in",
                options: SettingsCopy.outcomeLanguageOptions(chips.options),
                selection: chips.value
            ) { value in
                switch SettingsCopy.outcomeChipCode(value) {
                case .none: pickingOther = true
                case .some(let code): setPinned(code)
                }
            }
        }
    }

    private func setPinned(_ code: String?) {
        pinned = code
        Task {
            do { try await model.core().setOutcomeLanguage(code: code) }
            catch { model.show("Could not change the language") }
        }
    }

    private var languageDialog: some View {
        SettingsOptionDialog(
            title: "Outcome written in",
            options: SettingsCopy.languageOptions.map { (value: $0.code, label: $0.label) },
            selected: pinned.map { [$0] } ?? [],
            onChange: { setPinned($0) },
            onClose: { pickingOther = false }
        )
    }

    // MARK: Words
    private var wordsCard: some View {
        SettingsCard(title: "Words it should know") {
            VStack(alignment: .leading, spacing: 0) {
                if let terms {
                    FlowLayout(spacing: 8) {
                        ForEach(terms, id: \.id) { entry in
                            Button { draft = entry.term; dialog = .edit(entry) } label: {
                                HStack(spacing: 6) {
                                    Text(entry.term).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                                    if let note = SettingsValues.correctedNote(entry.corrected) {
                                        Text(note).font(Theme.body(12)).foregroundStyle(Theme.dim)
                                    }
                                }
                                .padding(.horizontal, 14).padding(.vertical, 8)
                                .settingsGlass(Capsule())
                                .contentShape(Capsule().inset(by: -6))
                                .accessibilityElement(children: .ignore)
                                .accessibilityLabel(SettingsValues.wordSpoken(term: entry.term, corrected: entry.corrected))
                            }
                            .settingsPress()
                        }
                        Button { draft = ""; dialog = .add } label: {
                            Text("Add").font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.cyan)
                                .padding(.horizontal, 14).padding(.vertical, 8)
                                .overlay(Capsule().strokeBorder(Theme.glassEdge, style: StrokeStyle(lineWidth: 0.5, dash: [3, 3])))
                                .contentShape(Capsule().inset(by: -6))
                        }
                        .settingsPress()
                    }
                    .padding(.top, 8)
                }
                if loadFailed && terms == nil {
                    Text("The words could not be read. Leave Settings and open it again.")
                        .font(Theme.body(13)).foregroundStyle(Theme.muted).padding(.top, 8)
                }
                SettingsNote(text: "Names and product words you fix in a transcript land here on their own.", top: 16)
                    .padding(.bottom, 12)
            }
        }
    }

    private var term: String { SettingsCopy.normalizeTerm(draft) }
    private var editing: VocabularyTerm? {
        if case .edit(let entry) = dialog { return entry }
        return nil
    }
    private var taken: Bool { !term.isEmpty && SettingsCopy.findTerm(terms ?? [], term, except: editing?.id) != nil }
    private var unchanged: Bool { editing.map { term == $0.term } ?? false }
    private var canSave: Bool { !term.isEmpty && !taken && !unchanged }

    private var wordDialog: some View {
        SettingsDialogCard(
            title: editing != nil ? "Change word" : "Add a word",
            description: taken ? "That word is already in the list." : nil,
            onDismiss: { dialog = nil }
        ) {
            SettingsTextField(placeholder: "e.g. Bergman & Co", text: $draft, radius: 14, height: 44) { Task { await save() } }
                .padding(.bottom, 16)
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                if let editing { RowButton(title: "Remove") { Task { await remove(editing) } } }
                RowButton(title: "Cancel") { dialog = nil }
                RowButton(title: "Save", disabled: !canSave) { Task { await save() } }
            }
        }
    }

    // MARK: Actions
    private func load() async {
        guard let core = try? await model.core() else { return }
        spoken = core.spokenLanguage()
        pinned = core.outcomeLanguage()
        autoAdd = core.learnCorrectedWords()
        let hviske = core.enginesHviskeStatus()
        hviskeEngine = core.enginesCapabilities().hviske
        hviskeModel = hviskeEngine && hviske.installed ? hviske.model : nil
        hviskeOn = await core.enginesHviskeForDanish()
        do { terms = SettingsCopy.sortTerms(try await core.vocabulary()) } catch { loadFailed = true }
    }

    private func save() async {
        guard let current = dialog, canSave else { return }
        dialog = nil
        do {
            let core = try await model.core()
            switch current {
            case .add:
                let entry = try await core.addVocabularyTerm(term: term)
                terms = SettingsCopy.withTerm(terms ?? [], entry)
            case .edit(let entry):
                try await core.renameVocabularyTerm(id: entry.id, term: term)
                var renamed = entry
                renamed.term = term
                terms = SettingsCopy.withTerm(terms ?? [], renamed)
            }
        } catch {
            model.show("The word could not be saved: \(model.message(error))")
        }
    }

    private func remove(_ entry: VocabularyTerm) async {
        dialog = nil
        do {
            try await model.core().removeVocabularyTerm(id: entry.id)
            terms = (terms ?? []).filter { $0.id != entry.id }
        } catch {
            model.show("The word could not be removed: \(model.message(error))")
        }
    }

    private func changeAutoAdd(_ value: Bool) {
        let previous = autoAdd
        autoAdd = value
        Task {
            do { try await model.core().setLearnCorrectedWords(on: value) }
            catch { autoAdd = previous }
        }
    }
}

// MARK: Speakers
/// Speakers: bulk naming, as a Settings card of one row per voice, across sessions. A name applies in every session the
/// voice is in.
struct SpeakersCard: View {
    @ObservedObject private var model = SettingsModel.shared
    @State private var voices: [SettingsVoice] = []
    @State private var naming: SettingsVoice?
    @State private var draft = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsCard(title: "Speakers", description: "Name a voice once and it is named in every session.", bottom: 12) {
                if voices.isEmpty {
                    SettingsRow(title: nil, description: "No voices yet. They appear here once a recording has been separated.")
                }
                ForEach(voices, id: \.id) { voice in
                    HStack(alignment: .top, spacing: 16) {
                        voiceText(voice)
                        RowButton(title: voice.named ? "Clear" : "Name…") {
                            if voice.named { Task { await name(voice, "") } } else { draft = ""; naming = voice }
                        }
                    }
                    .padding(.vertical, 15)
                    .frame(minHeight: 44)
                }
            }
            Text("Voice prints stay in the app's own store and are never part of an export unless you ask for them.")
                .font(Theme.body(12.5)).lineSpacing(3.5).foregroundStyle(Theme.lede)
                .padding(.horizontal, 2).padding(.bottom, 28)
        }
        .task { await load() }
        .settingsDialog(isPresented: naming != nil) {
            SettingsDialogCard(
                title: "Name \(naming?.name ?? "")",
                description: "The name applies in every session this voice is in.",
                onDismiss: { naming = nil }
            ) {
                SettingsTextField(placeholder: "Name", text: $draft, radius: 14, height: 46) {
                    if let naming, !draft.trimmingCharacters(in: .whitespaces).isEmpty { Task { await name(naming, draft) } }
                }
                Button {
                    if let naming { Task { await name(naming, draft) } }
                } label: {
                    Text("Save").font(Theme.body(15.5, weight: .semibold)).foregroundStyle(Theme.background)
                        .frame(maxWidth: .infinity).frame(minHeight: 48)
                        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Theme.foreground))
                }
                .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                .opacity(draft.trimmingCharacters(in: .whitespaces).isEmpty ? 0.4 : 1)
                .padding(.top, 16)
            }
        }
    }

    /// The row's text: the voice's name (dimmer while it is a placeholder) over "N sessions · M lines".
    private func voiceText(_ voice: SettingsVoice) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(voice.name).rowTitleStyle(color: voice.named ? Theme.foreground : Theme.lede)
            Text("\(count(voice.sessions, "session", "sessions")) · \(count(voice.lines, "line", "lines"))")
                .rowDescriptionStyle().padding(.top, 3)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func count(_ n: Int64, _ one: String, _ many: String) -> String { "\(n) \(n == 1 ? one : many)" }

    private func load() async {
        do { voices = try await model.core().settingsVoices() } catch { model.show(model.message(error)) }
    }

    private func name(_ voice: SettingsVoice, _ name: String) async {
        do {
            _ = try await model.core().settingsNameVoice(speakerId: voice.id, name: name)
            naming = nil
            await load()
        } catch { model.show(model.message(error)) }
    }
}

// MARK: Option dialog
/// A choice made from a Settings row, in a centred card: one option (picking closes it). Long lists get a search field.
struct SettingsOptionDialog: View {
    let title: String
    var description: String? = nil
    let options: [(value: String, label: String)]
    let selected: [String]
    /// A line under an option's label (12.5, what choosing it will do, or a date).
    var notes: [String: String] = [:]
    let onChange: (String) -> Void
    let onClose: () -> Void
    @State private var query = ""

    private var shown: [(value: String, label: String)] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return q.isEmpty ? options : options.filter { $0.label.lowercased().contains(q) }
    }

    var body: some View {
        SettingsDialogCard(title: title, description: description, onDismiss: onClose) {
            if options.count > 12 {
                SettingsTextField(placeholder: "Search", text: $query, radius: 13, height: 44).padding(.bottom, 8)
            }
            ScrollView {
                VStack(spacing: 0) {
                    if shown.isEmpty {
                        Text("Nothing matches.").font(Theme.body(14)).foregroundStyle(Theme.lede)
                            .padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    ForEach(Array(shown.enumerated()), id: \.offset) { index, option in
                        let on = selected.contains(option.value)
                        if index > 0 { Rectangle().fill(Theme.rule).frame(height: 1) }
                        Button {
                            onChange(option.value)
                            onClose()
                        } label: {
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(option.label)
                                        .font(Theme.body(15, weight: on ? .semibold : .regular)).foregroundStyle(Theme.foreground)
                                        .multilineTextAlignment(.leading)
                                    if let note = notes[option.value] {
                                        Text(note).font(Theme.body(12.5)).lineSpacing(2).foregroundStyle(Theme.lede)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                if on {
                                    Image(systemName: "checkmark").font(.system(size: 14, weight: .bold)).foregroundStyle(Theme.cyan)
                                }
                            }
                            .padding(.vertical, 10).frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(on ? .isSelected : [])
                    }
                }
            }
            .frame(maxHeight: min(UIScreen.main.bounds.height * 0.52, 420))
        }
    }
}

// MARK: Flow layout
/// Wraps its children onto lines (the chips: `flex flex-wrap gap-2`).
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(width: proposal.width ?? .infinity, subviews: subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = arrange(width: bounds.width, subviews: subviews)
        for (index, origin) in result.origins.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: .unspecified)
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> (size: CGSize, origins: [CGPoint]) {
        var origins: [CGPoint] = []
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0, maxX: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            origins.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            maxX = max(maxX, x - spacing)
        }
        return (CGSize(width: maxX, height: y + rowHeight), origins)
    }
}
