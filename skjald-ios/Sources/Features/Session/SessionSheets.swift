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
                Rectangle().fill(SessionStyle.sheet)
            }
    }
}

extension View {
    func sessionSheetChrome() -> some View { modifier(SessionSheetChrome()) }
}

/// A sheet's scrolling body with the web sheet's padding (`px-7 pt-3.5`, bottom 44 + safe area).
struct SheetBody<Content: View>: View {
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
            .tracking(SessionStyle.tracking(0.14, size: 12))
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
                .overlay(Capsule().strokeBorder(selected ? Theme.foreground : SessionStyle.hairline, lineWidth: 1.5))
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

    var body: some View {
        let moment = SessionLogic.formatMoment(target.t)
        SheetBody {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(moment.isEmpty ? "Correct a line" : "Line at \(moment)")
                    .font(Theme.body(20, weight: .bold))
                    .tracking(SessionStyle.tracking(-0.025, size: 20))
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
                        Rectangle().fill(SessionStyle.hairline).frame(height: 1)
                        SessionSwitchRow(
                            title: "Every line from this voice",
                            detail: everyLine ? "Renames this voice everywhere it appears, in every session." : "Only this line changes.",
                            isOn: $everyLine
                        )
                        .padding(.vertical, 12)
                        Rectangle().fill(SessionStyle.hairline).frame(height: 1)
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
                .background(SessionStyle.pinkWash, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(SessionStyle.pinkEdge, lineWidth: 1))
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
                .background(SessionStyle.lift, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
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
                        .overlay(Capsule().strokeBorder(SessionStyle.outline, lineWidth: 0.5))
                        .contentShape(Capsule())
                }
                .sessionPress()
                Button(action: save) {
                    Text("Save")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(SessionStyle.onSunset)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .background(Theme.sunsetDeep, in: Capsule())
                        .sunsetRim()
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

    var body: some View {
        SheetBody {
            Text("Tag \u{201C}\(sessionTitle)\u{201D}")
                .font(Theme.body(21, weight: .bold)).leading(21, 1.2)
                .tracking(SessionStyle.tracking(-0.025, size: 21))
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

            HStack(spacing: 10) {
                TextField("", text: $draft, prompt: Text("New tag, e.g. Hiring").foregroundColor(Theme.muted))
                    .submitLabel(.done)
                    .onSubmit(add)
                    .font(Theme.body(15.5))
                    .foregroundStyle(Theme.foreground)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 46)
                    .background(SessionStyle.lift.opacity(0.75), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(Theme.foreground.opacity(0.16), lineWidth: 0.5))
                    .accessibilityLabel("New tag")
                Button(action: add) {
                    Text("Add")
                        .font(Theme.body(14.5, weight: .semibold))
                        .foregroundStyle(Theme.background)
                        .padding(.horizontal, 16)
                        .frame(height: 46)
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

    var body: some View {
        SheetBody {
            Text("Transcribe again")
                .font(Theme.body(21, weight: .bold)).leading(21, 1.2)
                .tracking(SessionStyle.tracking(-0.025, size: 21))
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
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(SessionStyle.outline, lineWidth: 0.5))

            SessionFlexPair {
                Button(action: onCancel) {
                    Text("Cancel")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .overlay(Capsule().strokeBorder(SessionStyle.outline, lineWidth: 0.5))
                        .contentShape(Capsule())
                }
                .sessionPress()
                Button { onStart(language) } label: {
                    Text("Transcribe again")
                        .font(Theme.body(14, weight: .semibold)).foregroundStyle(SessionStyle.onSunset)
                        .frame(maxWidth: .infinity).frame(minHeight: 44)
                        .background(Theme.sunsetDeep, in: Capsule())
                        .sunsetRim()
                }
                .sessionPress()
            }
            .padding(.top, 18)
        }
        .sessionSheetChrome()
    }
}

// MARK: - Who is this?

/// Names one voice (the prototype's bottom sheet): "VOICE n OF N", a line to hear, the invite's names, people
/// already saved (the one it sounds like first), a new name, Remember this voice, and "Same person as". Naming a
/// voice moves on to the next one that has no name (`SessionModel.finishNaming`).
struct VoiceSheet: View {
    @ObservedObject var model: SessionModel
    @ObservedObject var audio: SessionAudio
    let voice: SessionVoice

    @State private var draft = ""
    @State private var busy = false

    private var session: SessionView? { model.session }
    private var invite: [String] {
        SessionLogic.nameSuggestions(attendees: model.inviteAttendees, voices: model.voices, renamingId: voice.id)
    }
    private var others: [SessionVoice] { model.voices.filter { $0.id != voice.id && $0.id != sessionMeSpeakerId } }
    private var saved: [SavedVoiceOption] {
        let match = model.voiceSuggestions.first { $0.speakerId == voice.id }.map { (id: $0.knownSpeakerId, name: $0.name) }
        return VoiceNaming.options(saved: model.savedVoices, suggestion: match)
    }
    private var hasDraft: Bool { !draft.trimmingCharacters(in: .whitespaces).isEmpty }

    /// A line of this voice to hear: one of 3 to 12 seconds if there is one, else the longest.
    private var sample: (t: Double, end: Double)? {
        let spans: [(t: Double, end: Double)] = (session?.lines ?? []).compactMap { line in
            guard line.speakerId == voice.id, let t = line.t else { return nil }
            return (t, max(line.end ?? t + 6, t + 1))
        }
        return spans.first { $0.end - $0.t >= 3 && $0.end - $0.t <= 12 } ?? spans.max { $0.end - $0.t < $1.end - $1.t }
    }

    private func run(_ work: @escaping () async -> Void) {
        guard !busy else { return }
        busy = true
        Task { await work(); busy = false }
    }

    var body: some View {
        SheetBody {
            if let step = VoiceNaming.step(done: model.voiceFlow.done, total: model.voiceFlow.total), !voice.named {
                SessionEyebrow(text: step, color: Theme.pink).padding(.bottom, 6)
            }
            Text("Who is this?")
                .font(Theme.body(26, weight: .bold)).leading(26, 1.1)
                .tracking(SessionStyle.tracking(-0.03, size: 26))
                .foregroundStyle(Theme.foreground)

            if let sample, audio.available { player(sample) }

            if !invite.isEmpty {
                label("From the invite")
                SessionFlow(spacing: 6) {
                    ForEach(invite, id: \.self) { name in
                        Button { save(name) } label: {
                            chipLabel { Text(name) }
                        }
                        .sessionPress().disabled(busy)
                    }
                }
            }

            if !saved.isEmpty {
                label("People you have saved")
                SessionFlow(spacing: 6) {
                    ForEach(saved) { option in
                        Button { run { await model.assignVoice(voice, to: option.person) } } label: {
                            chipLabel(highlight: option.soundsLike) {
                                Text(option.person.name)
                                if option.soundsLike {
                                    Text("SOUNDS LIKE").font(Theme.mono(12)).tracking(0.7).foregroundStyle(Theme.cyan)
                                }
                            }
                        }
                        .sessionPress().disabled(busy)
                        .accessibilityLabel(option.soundsLike ? "This is \(option.person.name). Sounds like them." : "This is \(option.person.name)")
                    }
                }
            }

            label("Someone new")
            HStack(spacing: 8) {
                TextField("", text: $draft, prompt: Text("A name").foregroundColor(Theme.dim))
                    .submitLabel(.done)
                    .onSubmit { if hasDraft { save(draft) } }
                    .font(Theme.body(16))
                    .foregroundStyle(Theme.foreground)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 48)
                    .sessionGlass(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .accessibilityLabel("Name")
                Button { save(draft) } label: {
                    Text("Add")
                        .font(Theme.body(15, weight: .semibold))
                        .foregroundStyle(hasDraft ? SessionStyle.onSunset : Theme.dim)
                        .padding(.horizontal, 20)
                        .frame(minHeight: 48)
                        .background {
                            if hasDraft { Capsule().fill(Theme.sunsetDeep).sunsetRim() } else { Capsule().strokeBorder(Theme.border, lineWidth: 0.5) }
                        }
                        .contentShape(Capsule())
                }
                .sessionPress().disabled(!hasDraft || busy)
            }

            rememberRow

            if !others.isEmpty {
                label("Same person as", top: 16)
                SessionFlow(spacing: 6) {
                    ForEach(others, id: \.id) { other in
                        Button { run { await model.mergeVoice(voice, into: other) } } label: { chipLabel { Text(other.name) } }
                            .sessionPress().disabled(busy)
                            .accessibilityLabel("Same person as \(other.name)")
                    }
                }
                Text("If one person was split into two voices. Every line moves over.")
                    .font(Theme.body(13)).leading(13, 1.4)
                    .foregroundStyle(Theme.dim)
                    .padding(.top, 8)
            }

            HStack {
                if voice.named {
                    Button { save("") } label: {
                        Text("Clear the name").font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.dim)
                            .frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).disabled(busy)
                }
                Spacer(minLength: 0)
                SessionOutlineButton(title: voice.named ? "Done" : "Not now") { model.closeVoiceSheet() }
            }
            .padding(.top, 12)
        }
        .sessionSheetChrome()
        .onReceive(audio.$current) { now in
            if audio.playing, let sample, now >= sample.end { audio.pause() }
        }
        .onDisappear { audio.pause() }
    }

    private func save(_ name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        run { await model.nameVoiceInSheet(voice, name: trimmed) }
    }

    private func label(_ text: String, top: CGFloat = 18) -> some View {
        SessionEyebrow(text: text).padding(.top, top).padding(.bottom, 8)
    }

    private func chipLabel<C: View>(highlight: Bool = false, @ViewBuilder _ content: () -> C) -> some View {
        HStack(spacing: 8) { content() }
            .font(Theme.body(14, weight: .semibold))
            .foregroundStyle(Theme.foreground)
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .background(Capsule().fill(highlight ? Theme.cyanFill : Color.clear))
            .overlay(Capsule().strokeBorder(highlight ? Theme.cyanBorder : Theme.border, lineWidth: 0.5))
            .contentShape(Capsule())
    }

    /// The gradient play disc, the cyan wave and "Hear a line · 0:08".
    private func player(_ sample: (t: Double, end: Double)) -> some View {
        let playing = audio.playing && audio.current >= sample.t && audio.current < sample.end
        return Button {
            if playing { audio.pause() } else { audio.playFrom(sample.t) }
        } label: {
            HStack(spacing: 12) {
                Image(systemName: playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(SessionStyle.onSunset)
                    .frame(width: 40, height: 40)
                    .background(Theme.sunset, in: Circle())
                VoiceWave(playing: playing)
                    .frame(maxWidth: .infinity)
                    .frame(height: 28)
                Text(VoiceNaming.sampleLabel(seconds: sample.end - sample.t, playing: playing))
                    .font(Theme.mono(12)).foregroundStyle(Theme.dim)
            }
            .padding(.leading, 10).padding(.trailing, 14).padding(.vertical, 10)
            .frame(minHeight: 56)
            .sessionGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, 14)
        .accessibilityLabel(playing ? "Pause the line" : "Hear a line from this voice")
    }

    private var rememberRow: some View {
        let on = model.rememberVoices
        return Button { Task { await model.setRememberVoices(!on) } } label: {
            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Remember this voice").font(Theme.body(15, weight: .semibold)).foregroundStyle(Theme.foreground)
                    Text(VoiceNaming.rememberNote(on: on))
                        .font(Theme.body(13)).leading(13, 1.4).foregroundStyle(Theme.muted)
                        .multilineTextAlignment(.leading)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Capsule()
                    .fill(on ? Theme.pink : SessionStyle.track)
                    .frame(width: 44, height: 26)
                    .overlay(alignment: on ? .trailing : .leading) { Circle().fill(Color.white).frame(width: 22, height: 22).padding(2) }
                    .animation(.easeOut(duration: 0.15), value: on)
            }
            .padding(.vertical, 6)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, 14)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(on ? "On" : "Off")
    }
}

/// 26 cyan bars; they move while the line plays.
private struct VoiceWave: View {
    let playing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var up = false

    var body: some View {
        HStack(spacing: 2) {
            ForEach(0..<26, id: \.self) { i in
                let height = 6 + abs(sin(Double(i) * 0.9)) * 18
                Capsule()
                    .fill(Theme.cyan.opacity(0.8))
                    .frame(width: 3, height: height)
                    .scaleEffect(y: playing && up && !reduceMotion ? 0.45 : 1)
                    .animation(playing && !reduceMotion ? .easeInOut(duration: 0.5).repeatForever(autoreverses: true).delay(Double(i % 7) / 14) : .default, value: up)
            }
        }
        .frame(maxWidth: .infinity)
        .onChange(of: playing) { now in up = now }
        .accessibilityHidden(true)
    }
}
