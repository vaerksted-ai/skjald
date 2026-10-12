import SwiftUI

/// What every sheet the session opens shares (IosSheet.tsx): the glass-sheet fill, 30 pt top radius,
/// a grabber, 28 pt side padding. SwiftUI supplies the detents, drag-to-dismiss and the motion.
private struct SessionSheetHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

private struct SessionSheetChrome: ViewModifier {
    /// The web's sheet is as tall as its content (max 88 % of the screen), not half the screen: the detent is
    /// the measured body plus the grabber, with Large kept for the keyboard.
    @State private var contentHeight: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .onPreferenceChange(SessionSheetHeightKey.self) { contentHeight = $0 }
            .presentationDetents(contentHeight > 0 ? [.height(contentHeight + 24), .large] : [.medium, .large])
            .presentationDragIndicator(.visible)
            .presentationCornerRadius(Theme.Radius.sheet)
            .presentationBackground {
                Rectangle().fill(.regularMaterial)
                Rectangle().fill(Theme.sheet)
            }
    }
}

extension View {
    func sessionSheetChrome() -> some View { modifier(SessionSheetChrome()) }
}

/// A sheet's scrolling body with the web sheet's padding (`px-7 pt-3.5`, bottom 44 + safe area).
private struct SheetBody<Content: View>: View {
    @ViewBuilder let content: Content
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) { content }
                .padding(.horizontal, 28)
                .padding(.top, 14)
                .padding(.bottom, 44)
                .background(GeometryReader { Color.clear.preference(key: SessionSheetHeightKey.self, value: $0.size.height) })
        }
    }
}

/// `EYEBROW` in EditLineDialog.tsx: `pb-2 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted`.
private struct SheetEyebrow: View {
    let text: String
    var body: some View {
        Text(text.uppercased())
            .font(Theme.mono(12))
            .tracking(Theme.tracking(0.14, size: 12))
            .foregroundStyle(Theme.muted)
            .padding(.top, 18).padding(.bottom, 8)
    }
}

/// The chip of the sheets: `rounded-full border-[1.5px] font-semibold`, selected = filled with ink.
private struct SheetChip: View {
    let title: String
    let selected: Bool
    var horizontal: CGFloat
    var vertical: CGFloat
    var size: CGFloat
    var minHeight: CGFloat = 44
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(Theme.body(size, weight: .semibold))
                .foregroundStyle(selected ? Theme.background : Theme.lede)
                .padding(.horizontal, horizontal).padding(.vertical, vertical)
                .background(selected ? Theme.foreground : .clear, in: Capsule())
                .overlay(Capsule().strokeBorder(selected ? Theme.foreground : Theme.hairlineSolid, lineWidth: 1.5))
                .frame(minHeight: minHeight)
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A row with a label and a switch (`border-y border-hairline`).
private struct SessionSwitchRow: View {
    let title: String
    var detail: String?
    var titleSize: CGFloat = 14.5
    @Binding var isOn: Bool

    var body: some View {
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Theme.body(titleSize, weight: .semibold)).foregroundStyle(Theme.foreground)
                if let detail {
                    Text(detail).font(Theme.body(12.5)).leading(12.5, 1.45).foregroundStyle(Theme.lede)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Toggle("", isOn: $isOn).labelsHidden().tint(Theme.cyan)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .onTapGesture { isOn.toggle() }
    }
}

// MARK: - Correct a line

/// Correct a line (EditLineDialog.tsx): who said it, whether that renames the voice everywhere, what
/// the engine may have meant for a word it was unsure of, and what was said. The original stays;
/// this is an overlay.
struct EditLineSheet: View {
    @ObservedObject var model: SessionModel
    let target: SessionEditTarget
    let speakers: [SessionSpeaker]
    let onHear: () -> Void
    let onCancel: () -> Void
    let onSave: (SessionLogic.EditResult) -> Void

    @State private var text: String
    @State private var speakerId: String?
    @State private var everyLine = true
    @State private var heard: String?
    @State private var options: [String] = []
    @State private var picked: String?
    @State private var addToVocabulary = true
    @FocusState private var focused: Bool

    init(model: SessionModel, target: SessionEditTarget, speakers: [SessionSpeaker], onHear: @escaping () -> Void, onCancel: @escaping () -> Void, onSave: @escaping (SessionLogic.EditResult) -> Void) {
        self.model = model
        self.target = target
        self.speakers = speakers
        self.onHear = onHear
        self.onCancel = onCancel
        self.onSave = onSave
        _text = State(initialValue: target.text)
        _speakerId = State(initialValue: target.speakerId)
        _heard = State(initialValue: target.uncertainWord)
    }

    private var speakerChanged: Bool { speakerId != nil && speakerId != target.speakerId }

    /// Headers and dense rows stop growing at accessibility2 (T-04).
    var body: some View { baseBody.denseTypeSize() }
    @ViewBuilder private var baseBody: some View {
        let moment = SessionLogic.formatMoment(target.t)
        SheetBody {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(moment.isEmpty ? "Correct a line" : "Line at \(moment)")
                    .font(Theme.body(20, weight: .bold))
                    .tracking(Theme.tracking(-0.025, size: 20))
                    .foregroundStyle(Theme.foreground)
                Spacer(minLength: 0)
                if target.t != nil {
                    Button(action: onHear) {
                        Text("Hear it").font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.cyan)
                            .padding(.horizontal, 4).frame(minHeight: 44)
                    }
                    .buttonStyle(.plain)
                    .padding(.vertical, -12)
                }
            }

            if !speakers.isEmpty {
                SheetEyebrow(text: "Who said it")
                SessionFlow(spacing: 7) {
                    ForEach(speakers, id: \.id) { sp in
                        SheetChip(title: sp.name, selected: sp.id == speakerId, horizontal: 13, vertical: 7, size: 13.5) {
                            speakerId = sp.id
                        }
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Who said it")
                if speakerChanged {
                    VStack(spacing: 0) {
                        Rectangle().fill(Theme.hairlineSolid).frame(height: 1)
                        SessionSwitchRow(
                            title: "Every line from this voice",
                            detail: everyLine ? "Renames this voice everywhere it appears, in every session." : "Only this line changes.",
                            isOn: $everyLine
                        )
                        .padding(.vertical, 12)
                        Rectangle().fill(Theme.hairlineSolid).frame(height: 1)
                    }
                    .padding(.top, 14)
                }
            }

            if target.lowConfidence {
                VStack(alignment: .leading, spacing: 0) {
                    Text(SessionLogic.uncertainNote(confidence: target.confidence, heard: heard, hasOptions: !options.isEmpty, picked: picked != nil))
                        .font(Theme.body(13.5)).leading(13.5, 1.45)
                        .foregroundStyle(Theme.foreground)
                    if !options.isEmpty {
                        SessionFlow(spacing: 7) {
                            ForEach(options, id: \.self) { option in
                                SheetChip(title: option, selected: option == picked, horizontal: 12, vertical: 6, size: 13) {
                                    text = SessionLogic.applyChoice(text, replacing: [picked, heard], choice: option)
                                    picked = option
                                }
                            }
                        }
                        .padding(.top, 10)
                        VStack(spacing: 0) {
                            Rectangle().fill(Theme.foreground.opacity(0.10)).frame(height: 1)
                            SessionSwitchRow(title: "Add the choice to Vocabulary", titleSize: 13.5, isOn: $addToVocabulary)
                                .padding(.top, 11)
                        }
                        .padding(.top, 12)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 13)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.pinkWash, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.pinkEdge, lineWidth: 1))
                .padding(.top, 16).padding(.bottom, 14)
            }

            SheetEyebrow(text: "What was said")
            TextField("", text: $text, axis: .vertical)
                .lineLimit(2...6)
                .focused($focused)
                .submitLabel(.done)
                .onSubmit { save() }
                .font(Theme.body(16)).leading(16, 1.45)
                .foregroundStyle(Theme.foreground)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(Theme.liftField, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(Theme.foreground.opacity(0.16), lineWidth: 0.5))
                .accessibilityLabel("What was said")

            Text("The original stays in the file. Corrections feed the outcome the next time it is written.")
                .font(Theme.body(12.5)).leading(12.5, 1.5)
                .foregroundStyle(Theme.muted)
                .padding(.top, 8)

            SessionFlexPair {
                Button(action: onCancel) {
                    Text("Cancel")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                        .contentShape(Capsule())
                }
                .sessionPress()
                Button(action: save) {
                    Text("Save")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.onSunset)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .background(Theme.sunset, in: Capsule())
                }
                .sessionPress()
            }
            .padding(.top, 18)
        }
        .task {
            focused = true
            guard target.lowConfidence else { return }
            if let s = await model.lineSuggestions(lineId: target.lineId) {
                if let h = s.heard { heard = h }
                var seen = Set<String>()
                options = s.options.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty && seen.insert($0).inserted }.prefix(3).map { $0 }
            }
        }
        .sessionSheetChrome()
    }

    private func save() {
        onSave(.init(text: text, speakerId: speakerId, everyLineFromVoice: everyLine, addToVocabulary: picked != nil ? addToVocabulary : nil))
    }
}

// MARK: - Tag

/// Tag picker (IosTagPicker.tsx): existing tags as chips, a new-tag field with Add, and the rule
/// line. Tapping the selected chip untags.
struct TagPickerSheet: View {
    let sessionTitle: String
    let currentTag: String?
    let tags: [String]
    let rules: [SessionTagRule]
    let onPick: (String?) -> Void

    @State private var draft = ""

    /// Headers and dense rows stop growing at accessibility2 (T-04).
    var body: some View { baseBody.denseTypeSize() }
    @ViewBuilder private var baseBody: some View {
        SheetBody {
            Text("Tag \u{201C}\(sessionTitle)\u{201D}")
                .font(Theme.body(21, weight: .bold)).leading(21, 1.2)
                .tracking(Theme.tracking(-0.025, size: 21))
                .foregroundStyle(Theme.foreground)

            if !tags.isEmpty {
                SessionFlow(spacing: 8) {
                    ForEach(tags, id: \.self) { tag in
                        let on = currentTag?.lowercased() == tag.lowercased()
                        SheetChip(title: tag, selected: on, horizontal: 15, vertical: 9, size: 14.5) {
                            onPick(on ? nil : tag)
                        }
                    }
                }
                .padding(.top, 16)
            }

            AdaptiveStack(spacing: 10) {
                TextField("", text: $draft, prompt: Text("New tag, e.g. Hiring").foregroundColor(Theme.muted))
                    .submitLabel(.done)
                    .onSubmit(add)
                    .font(Theme.body(15.5))
                    .foregroundStyle(Theme.foreground)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 46)
                    .background(Theme.liftField.opacity(0.75), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.foreground.opacity(0.16), lineWidth: 0.5))
                    .accessibilityLabel("New tag")
                Button(action: add) {
                    Text("Add")
                        .font(Theme.body(14.5, weight: .semibold))
                        .foregroundStyle(Theme.background)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 46)
                        .background(Theme.foreground, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                }
                .buttonStyle(.plain)
            }
            .padding(.top, 14)

            if let line = SessionLogic.tagRuleLine(tag: currentTag, rules: rules) {
                Text(line)
                    .font(Theme.body(14.5)).leading(14.5, 1.5)
                    .foregroundStyle(Theme.lede)
                    .padding(.top, 16)
            }
        }
        .sessionSheetChrome()
    }

    private func add() {
        let name = draft.trimmingCharacters(in: .whitespaces)
        if !name.isEmpty { onPick(name) }
    }
}

// MARK: - Transcribe again

/// "Transcribe and write up again": which language to listen for, then go. The choice is for this
/// run only (ReprocessDialog.tsx).
struct ReprocessSheet: View {
    let initialLanguage: String
    /// The languages heard in this meeting: they head the list.
    var heard: [String] = []
    let onCancel: () -> Void
    let onStart: (String) -> Void

    @State private var language: String

    init(initialLanguage: String, heard: [String] = [], onCancel: @escaping () -> Void, onStart: @escaping (String) -> Void) {
        self.initialLanguage = initialLanguage
        self.heard = heard
        self.onCancel = onCancel
        self.onStart = onStart
        _language = State(initialValue: initialLanguage)
    }

    /// Headers and dense rows stop growing at accessibility2 (T-04).
    var body: some View { baseBody.denseTypeSize() }
    @ViewBuilder private var baseBody: some View {
        SheetBody {
            Text("Transcribe again")
                .font(Theme.body(21, weight: .bold)).leading(21, 1.2)
                .tracking(Theme.tracking(-0.025, size: 21))
                .foregroundStyle(Theme.foreground)
            Text("The recording is transcribed from the start and the write-up is written again. The new transcript replaces the old one, so corrections and speaker names are lost.")
                .font(Theme.body(13.5)).leading(13.5, 1.5)
                .foregroundStyle(Theme.lede)
                .padding(.top, 8)

            SheetEyebrow(text: "Language spoken")
            Picker("Language spoken", selection: $language) {
                ForEach(SessionLanguages.options(heard: heard), id: \.code) { Text($0.name).tag($0.code) }
            }
            .pickerStyle(.menu)
            .tint(Theme.foreground)
            .font(Theme.body(14.5, weight: .semibold))
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.horizontal, 12)
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))

            SessionFlexPair {
                Button(action: onCancel) {
                    Text("Cancel")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                        .contentShape(Capsule())
                }
                .sessionPress()
                Button { onStart(language) } label: {
                    Text("Transcribe again")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.onSunset)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .background(Theme.sunset, in: Capsule())
                }
                .sessionPress()
            }
            .padding(.top, 18)
        }
        .sessionSheetChrome()
    }
}

// MARK: - Who is this?

/// Names one voice (or clears its name), a centred card on every device (RenameVoiceDialog in
/// OutcomeTab.tsx). A name applies in every meeting the voice is in.
struct RenameVoiceCard: View {
    let voice: SessionVoice
    let guesses: [String]
    /// The other voices in this meeting that this one can be merged into ("Same person as...").
    let others: [SessionVoice]
    /// People already saved from other meetings: one tap says "this is them".
    var saved: [SavedVoiceChoice] = []
    let onClose: () -> Void
    let onSave: (SessionVoice, String) async -> Void
    let onMerge: (SessionVoice, SessionVoice) async -> Void
    var onAssign: (SessionVoice, SavedVoiceChoice) async -> Void = { _, _ in }

    @State private var draft: String
    @State private var busy = false
    @FocusState private var focused: Bool

    init(
        voice: SessionVoice, guesses: [String], others: [SessionVoice], saved: [SavedVoiceChoice] = [],
        onClose: @escaping () -> Void,
        onSave: @escaping (SessionVoice, String) async -> Void,
        onMerge: @escaping (SessionVoice, SessionVoice) async -> Void,
        onAssign: @escaping (SessionVoice, SavedVoiceChoice) async -> Void = { _, _ in }
    ) {
        self.voice = voice
        self.guesses = guesses
        self.others = others
        self.saved = saved
        self.onClose = onClose
        self.onSave = onSave
        self.onMerge = onMerge
        self.onAssign = onAssign
        _draft = State(initialValue: voice.named ? voice.name : "")
    }

    private func save(_ name: String) {
        guard !busy else { return }
        busy = true
        Task { await onSave(voice, name.trimmingCharacters(in: .whitespaces)); busy = false }
    }

    private func assign(to person: SavedVoiceChoice) {
        guard !busy else { return }
        busy = true
        Task { await onAssign(voice, person); busy = false }
    }

    private func merge(into other: SessionVoice) {
        guard !busy else { return }
        busy = true
        Task { await onMerge(voice, other); busy = false }
    }

    /// Headers and dense rows stop growing at accessibility2 (T-04).
    var body: some View { baseBody.denseTypeSize() }
    @ViewBuilder private var baseBody: some View {
        ZStack {
            Theme.scrim.ignoresSafeArea().onTapGesture(perform: onClose)
            VStack(alignment: .leading, spacing: 0) {
                Text("Who is this?")
                    .font(Theme.body(21, weight: .bold)).leading(21, 1.2)
                    .tracking(Theme.tracking(-0.025, size: 21))
                    .foregroundStyle(Theme.foreground)
                Text("Name a voice once and it is named in every meeting it is in.")
                    .font(Theme.body(14)).leading(14, 1.5)
                    .foregroundStyle(Theme.muted)
                    .padding(.top, 8)

                if !guesses.isEmpty {
                    SessionEyebrow(text: "From the invite").padding(.top, 16)
                    SessionFlow(spacing: 6) {
                        ForEach(guesses, id: \.self) { g in
                            Button { save(g) } label: {
                                Text(g)
                                    .font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 36)
                                    .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                                    .contentShape(Capsule())
                            }
                            .sessionPress()
                            .disabled(busy)
                            .opacity(busy ? 0.5 : 1)
                        }
                    }
                    .padding(.top, 8)
                }

                if !saved.isEmpty {
                    SessionEyebrow(text: "People you have saved").padding(.top, 16)
                    Text("Tap one if this is them. The saved voice learns from this meeting, so it is recognised next time.")
                        .font(Theme.body(13)).leading(13, 1.5)
                        .foregroundStyle(Theme.dim)
                        .padding(.top, 4)
                    SessionFlow(spacing: 6) {
                        ForEach(saved) { person in
                            Button { assign(to: person) } label: {
                                Text(person.name)
                                    .font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 36)
                                    .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                                    .contentShape(Capsule())
                            }
                            .sessionPress()
                            .disabled(busy)
                            .opacity(busy ? 0.5 : 1)
                            .accessibilityLabel("This is \(person.name)")
                        }
                    }
                    .padding(.top, 8)
                }

                TextField("", text: $draft, prompt: Text("A name").foregroundColor(Theme.dim))
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { if !draft.trimmingCharacters(in: .whitespaces).isEmpty { save(draft) } }
                    .font(Theme.body(16))
                    .foregroundStyle(Theme.foreground)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(Theme.hover, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
                    .padding(.top, 16)
                    .accessibilityLabel("Name")

                if !others.isEmpty {
                    SessionEyebrow(text: "Same person as").padding(.top, 20)
                    Text("If the recording split one person into two voices, fold this one into the other. Every line moves over.")
                        .font(Theme.body(13)).leading(13, 1.5)
                        .foregroundStyle(Theme.dim)
                        .padding(.top, 4)
                    SessionFlow(spacing: 6) {
                        ForEach(others, id: \.id) { other in
                            Button { merge(into: other) } label: {
                                Text(other.name)
                                    .font(Theme.body(13.5, weight: .semibold)).foregroundStyle(Theme.foreground)
                                    .padding(.horizontal, 12)
                                    .frame(minHeight: 36)
                                    .overlay(Capsule().strokeBorder(Theme.border, lineWidth: 0.5))
                                    .contentShape(Capsule())
                            }
                            .sessionPress()
                            .disabled(busy)
                            .opacity(busy ? 0.5 : 1)
                            .accessibilityLabel("Same person as \(other.name)")
                        }
                    }
                    .padding(.top, 8)
                }

                AdaptiveStack(spacing: 10) {
                    if voice.named {
                        Button { save("") } label: {
                            Text("Clear the name").font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.dim)
                                .padding(.horizontal, 4).frame(minHeight: 44)
                        }
                        .buttonStyle(.plain)
                    }
                    Spacer(minLength: 0)
                    SessionOutlineButton(title: "Cancel", action: onClose)
                    SessionSunsetButton(title: "Save", disabled: draft.trimmingCharacters(in: .whitespaces).isEmpty || busy) { save(draft) }
                }
                .padding(.top, 20)
            }
            .padding(24)
            .frame(maxWidth: 380)
            .glassSheet(RoundedRectangle(cornerRadius: 22, style: .continuous))
            .padding(.horizontal, 16)
            .transition(.opacity.combined(with: .scale(scale: 0.98)))
            .onAppear { focused = true }
        }
    }
}
