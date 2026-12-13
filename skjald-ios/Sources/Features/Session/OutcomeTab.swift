import SwiftUI

/// The Outcome tab (OutcomeTab.tsx, design handoff v5): the date line, the title, the lede Skjald
/// wrote in serif, Decided (ruled items), To do (tap to tick), Who spoke (tap to name) and one inline
/// "did you mean" card.
struct OutcomeTab: View {
    @ObservedObject var model: SessionModel
    let session: SessionView
    @ObservedObject private var sync = SyncModel.shared

    var body: some View {
        let outcome = session.outcome
        let hasContent = SessionLogic.hasContent(outcome)
        let writing = outcome.status == "pending"

        VStack(alignment: .leading, spacing: 0) {
            // The date line, then where the write-up was made (nothing when the core does not know).
            // Side by side while they fit, stacked at large sizes (T-04).
            HStack(alignment: .top, spacing: 8) {
                ViewThatFits(in: .horizontal) {
                    dateLine(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
                    dateLine(VStackLayout(alignment: .leading, spacing: 4))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                // The header holds only Back, the tabs and Send, so the rest of the old "..." menu lives here.
                SessionOverflowMenu(model: model, session: session)
                    .padding(.top, -14).padding(.trailing, -12)
            }
            .denseTypeSize()
            CalendarLinkRow(link: model.link)
            CalendarSuggestionCard(link: model.link)

            EditableTitle(
                title: session.title,
                editing: model.renaming,
                onEditingChange: { model.renaming = $0 },
                onSave: { next in Task { await model.rename(to: next) } }
            )
            .denseTypeSize()
            .padding(.top, 12)

            if model.professionalUse {
                ProfessionalRows(model: model, session: session)
                    .padding(.top, 14)
            }

            if !hasContent {
                VStack(alignment: .leading, spacing: 0) {
                    Text(SessionLogic.emptyOutcomeText(status: outcome.status, error: outcome.error, memoryMB: ProcessMemory.footprintMB()))
                        .font(Theme.serif(19)).italic()
                        .leading(19, 1.5)
                        .foregroundStyle(Theme.lede)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(writing ? .updatesFrequently : [])
                    if !writing {
                        Button { Task { await model.writeOutcome() } } label: {
                            Text("Write it up")
                                .font(Theme.body(14, weight: .semibold))
                                .foregroundStyle(Theme.foreground)
                                .padding(.horizontal, 18)
                                .frame(minHeight: 44)
                                .sessionGlass(Capsule())
                        }
                        .sessionPress()
                        .padding(.top, 20)
                    }
                }
                .padding(.top, 24)
            } else {
                if outcome.status == "failed" {
                    Text("Writing it up again failed\(outcome.error.map { ": \($0)" } ?? ""). This is the earlier write-up.")
                        .font(Theme.body(14))
                        .leading(14, 1.5)
                        .foregroundStyle(Theme.dim)
                        .padding(.top, 16)
                }
                if !outcome.summary.isEmpty {
                    // One block per paragraph, with a real gap between them (a blank line in a Text is a full line high).
                    VStack(alignment: .leading, spacing: 16) {
                        ForEach(Array(SessionLogic.paragraphs(outcome.summary).enumerated()), id: \.offset) { _, paragraph in
                            Text(paragraph)
                                .font(Theme.serif(19))
                                .leading(19, 1.5)
                                .foregroundStyle(Theme.lede)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .padding(.top, 24)
                }
                // Only notes taken during the meeting were there when the write-up was made (-1 = added afterwards).
                if let line = VoiceNaming.notesLine(count: session.notes.filter { $0.t >= 0 }.count) {
                    Button { model.changeTab(.notes) } label: {
                        Text(line)
                            .font(Theme.body(14, weight: .semibold))
                            .foregroundStyle(Theme.cyan)
                            .frame(minHeight: 44, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .padding(.top, 14)
                }
                if !outcome.decisions.isEmpty {
                    decided(outcome.decisions).padding(.top, 36)
                }
                if !outcome.actions.isEmpty {
                    todo(outcome.actions).padding(.top, 32)
                }
            }

            QuotesSection(model: model)
            WhoSpoke(model: model, session: session)
            DoubtCard(model: model, session: session)

            if let consent = session.consent {
                Text("Consent: announced \u{00B7} \(Self.regionLabel(consent.region)).")
                    .font(Theme.body(13))
                    .leading(13, 1.5)
                    .foregroundStyle(Theme.dim)
                    .padding(.top, 36)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .transition(.opacity)
    }

    // MARK: Sections

    private func decided(_ items: [SessionOutcomeItem]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            SessionSectionLabel(text: "Decided")
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                VStack(spacing: 0) {
                    SessionRule()
                    Text(item.text)
                        .font(Theme.body(16))
                        .leading(16, 1.45)
                        .foregroundStyle(Theme.foreground)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 14)
                }
            }
        }
    }

    private func dateLine<L: Layout>(_ layout: L) -> some View {
        layout {
            SessionEyebrow(text: SessionLogic.outcomeWhen(startedAt: session.startedAt, duration: session.duration))
            if let place = SessionLogic.processedOnTag(session.processedOn) {
                SessionEyebrow(text: place, color: Theme.cyan)
                    .accessibilityLabel(place == "CLOUD" ? "Written in Skjald Cloud" : "Written on this device")
            }
            // After the processed-on tag, for a meeting the service has acknowledged (T-28; never while sync is off).
            if let tag = SyncCopy.sessionTag(synced: sync.isSynced(session.id)) {
                SessionEyebrow(text: tag.text, color: Theme.cyan).accessibilityLabel(tag.spoken)
            }
        }
    }

    private func todo(_ items: [SessionOutcomeItem]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline) {
                    SessionSectionLabel(text: "To do")
                    Spacer(minLength: 12)
                    // "1 OF 2": the ticks are stored in the core, so every device shows the same count.
                    SessionEyebrow(text: SessionLogic.todoProgress(items), color: Theme.dim)
                        .accessibilityLabel("\(SessionLogic.todoProgress(items)) done")
                }
                VStack(alignment: .leading, spacing: 4) {
                    SessionSectionLabel(text: "To do")
                    SessionEyebrow(text: SessionLogic.todoProgress(items), color: Theme.dim)
                        .accessibilityLabel("\(SessionLogic.todoProgress(items)) done")
                }
            }
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                let isDone = item.done
                VStack(spacing: 0) {
                    SessionRule()
                    Button { toggle(item) } label: {
                        HStack(alignment: .top, spacing: 12) {
                            ZStack {
                                Circle()
                                    .strokeBorder(isDone ? Theme.pink : Theme.foreground.opacity(0.30), lineWidth: 1.5)
                                    .background(Circle().fill(isDone ? Theme.pink : .clear))
                                if isDone {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 11, weight: .heavy))
                                        .foregroundStyle(SessionStyle.onSunset)
                                }
                            }
                            .frame(width: 20, height: 20)
                            .padding(.top, 2)
                            Group {
                                if let owner = item.owner {
                                    Text(item.text) + Text(" \u{00B7} \(owner)").foregroundColor(Theme.dim)
                                } else {
                                    Text(item.text)
                                }
                            }
                            .font(Theme.body(16))
                            .leading(16, 1.45)
                            .strikethrough(isDone)
                            .foregroundStyle(isDone ? Theme.dim : Theme.foreground)
                            .multilineTextAlignment(.leading)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.vertical, 14)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityValue(isDone ? "Done" : "Not done")
                }
            }
        }
    }

    // MARK: Ticks (stored in the core, keyed by the item's text; see SessionModel.setTick)

    private func toggle(_ item: SessionOutcomeItem) {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        Task { await model.setTick(item, done: !item.done) }
    }

    /// `consentWordingFor(region).label`: the prototype's names for the three regions, else the
    /// English region name.
    static func regionLabel(_ region: String) -> String {
        switch region {
        case "DK": return "Danmark"
        case "DE": return "Deutschland"
        case "FR": return "France"
        default:
            if region.isEmpty { return region }
            return Locale(identifier: "en").localizedString(forRegionCode: region) ?? region
        }
    }
}

// MARK: - Overflow menu

/// The meeting's other actions (the header's "..." before the prototype's header): write it up again, transcribe
/// again, rename, tag and delete.
struct SessionOverflowMenu: View {
    @ObservedObject var model: SessionModel
    let session: SessionView

    var body: some View {
        let busy = session.outcome.status == "pending" || model.reprocessing != nil
        Menu {
            Button("Write it up again") { Task { await model.writeOutcome() } }
                .disabled(busy)
            if session.audioPath != nil {
                Button("Transcribe and write up again") { model.reprocess() }
                    .disabled(busy)
            }
            if model.partial {
                Button("Transcribe the rest") { Task { await model.transcribeRest() } }
                    .disabled(busy)
            }
            Button("Rename") { model.startRename() }
            Button {
                model.tagOpen = true
            } label: {
                if let tag = session.tag {
                    Text("Change the tag")
                    Text(tag)
                } else {
                    Text("Tag this meeting")
                }
            }
            Button("Link to a calendar event") { model.link.openSheet() }
            Divider()
            Button("Delete this meeting", role: .destructive) { model.deleteAsked = true }
        } label: {
            Image(systemName: "ellipsis")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(Theme.muted)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("More")
    }
}

// MARK: - Title

/// The meeting's title with a pencil after it: tap to rename. Return or leaving the field saves;
/// an empty or unchanged title keeps the old one.
private struct EditableTitle: View {
    let title: String
    let editing: Bool
    let onEditingChange: (Bool) -> Void
    let onSave: (String) -> Void

    @State private var draft = ""
    @FocusState private var focused: Bool

    private var font: Font { Theme.body(32, weight: .bold) }

    var body: some View {
        Group {
            if editing {
                TextField("", text: $draft, axis: .vertical)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { focused = false }
                    .onChange(of: draft) { value in
                        // The web field turns a newline into a space.
                        if value.contains("\n") { draft = value.replacingOccurrences(of: "\n", with: " ") }
                    }
                    .onChange(of: focused) { isFocused in
                        if !isFocused { onSave(draft) }
                    }
                    .onAppear {
                        draft = title
                        focused = true
                    }
                    .accessibilityLabel("Meeting title")
            } else {
                Button { onEditingChange(true) } label: {
                    // The pencil trails the last word (inline, so a two-line title keeps it at the end).
                    (Text(title) + Text(" ") + Text(Image(systemName: "pencil")).font(.system(.body, weight: .medium)).foregroundColor(Theme.dim))
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Rename \u{201C}\(title)\u{201D}")
            }
        }
        .font(font)
        .tracking(SessionStyle.tracking(-0.035, size: 32))
        .leading(32, 1.1)
        .foregroundStyle(Theme.foreground)
        .fixedSize(horizontal: false, vertical: true)
    }
}

// MARK: - Who spoke

private struct WhoSpoke: View {
    @ObservedObject var model: SessionModel
    let session: SessionView

    @State private var declined: String?

    private var attendees: [String] { model.inviteAttendees ?? [] }
    private var guess: SessionLogic.SpeakerGuess? {
        SessionLogic.singleGuest(speakers: session.speakers, voices: model.voices, attendees: attendees)
    }
    private var declinedKey: String { "skjald.speaker-guess-declined.\(session.id)" }
    @State private var declinedVoices: [String] = []
    private var declinedVoicesKey: String { "skjald.voice-suggestion-declined.\(session.id)" }
    private func suggestionKey(_ s: VoiceSuggestionRecord) -> String { "\(s.speakerId)|\(s.knownSpeakerId)" }
    /// A voice that still has no name and sounds like a saved person, not yet answered with "No".
    private var suggestion: VoiceSuggestionRecord? {
        model.voiceSuggestions.first { s in
            !declinedVoices.contains(suggestionKey(s)) && model.voices.contains { $0.id == s.speakerId && !$0.named }
        }
    }

    private static let tones: [Color] = [Theme.pink, SessionStyle.violet, Theme.cyan]

    var body: some View {
        if !model.voices.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SessionSectionLabel(text: "Who spoke").padding(.top, 32)
                Text(VoiceNaming.whoNote(unnamed: model.voices.filter { !$0.named && $0.id != sessionMeSpeakerId }.count, linkedTitle: model.link.linked?.title))
                    .font(Theme.body(14)).leading(14, 1.45)
                    .foregroundStyle(Theme.muted)
                    .padding(.top, 6)
                SessionFlow(spacing: 8) {
                    ForEach(Array(model.voices.enumerated()), id: \.element.id) { i, voice in
                        chip(voice, index: i)
                    }
                }
                .padding(.top, 12)

                if let note = model.voiceMessage {
                    Text(note)
                        .font(Theme.serif(16)).italic()
                        .foregroundStyle(Theme.cyan)
                        .padding(.top, 16)
                        .transition(.opacity)
                        .accessibilityAddTraits(.updatesFrequently)
                }

                if let guess, declined != guess.name {
                    GuessCard(prompt: SessionLogic.speakerGuessPrompt(guess), onYes: {
                        if let voice = model.voices.first(where: { $0.id == guess.voiceId }) {
                            _ = await model.nameVoice(voice, name: guess.name)
                        }
                    }, onNo: {
                        declined = guess.name
                        UserDefaults.standard.set(guess.name, forKey: declinedKey)
                    })
                    .padding(.top, 20)
                    .transition(.opacity)
                } else if let suggestion {
                    GuessCard(prompt: SessionLogic.voiceSuggestionPrompt(name: suggestion.name), onYes: {
                        await model.acceptVoiceSuggestion(suggestion)
                    }, onNo: {
                        declinedVoices.append(suggestionKey(suggestion))
                        UserDefaults.standard.set(declinedVoices, forKey: declinedVoicesKey)
                    })
                    .padding(.top, 20)
                    .transition(.opacity)
                }
            }
            .onAppear {
                declined = UserDefaults.standard.string(forKey: declinedKey)
                declinedVoices = UserDefaults.standard.stringArray(forKey: declinedVoicesKey) ?? []
            }
        }
    }

    private func chip(_ voice: SessionVoice, index: Int) -> some View {
        let unnamed = !voice.named && voice.id != sessionMeSpeakerId
        let body = HStack(spacing: 8) {
            Text(SessionLogic.speakerInitial(voice.name, named: voice.named))
                .font(Theme.body(12, weight: .semibold))
                .foregroundStyle(SessionStyle.onSunset)
                .frame(width: 22, height: 22)
                .background(Self.tones[index % Self.tones.count], in: Circle())
                .accessibilityHidden(true)
            Text(voice.name).font(Theme.body(14, weight: .semibold)).foregroundStyle(Theme.foreground)
            Text(unnamed ? "Name it" : SessionLogic.shareLabel(voice.share))
                .font(Theme.body(14)).foregroundStyle(unnamed ? Theme.pink : Theme.dim)
        }
        .padding(.leading, 8).padding(.trailing, 14).padding(.vertical, 6)
        .frame(minHeight: 44)
        .sessionGlass(Capsule())
        .overlay {
            // An unnamed voice has a dashed pink edge: it still needs an answer.
            if unnamed { Capsule().strokeBorder(Theme.pink, style: StrokeStyle(lineWidth: 1, dash: [4, 3])) }
        }
        return Group {
            if voice.id == sessionMeSpeakerId {
                body
            } else {
                Button { model.openVoice(voice) } label: { body }
                    .sessionPress()
                    .accessibilityLabel(unnamed ? "\(voice.name). Name it" : "\(voice.name), \(SessionLogic.shareLabel(voice.share)) of the talk. Rename")
            }
        }
    }
}

/// The inline "did you mean" card for a voice: only asked when the meeting has two speakers and the
/// invite names exactly one other person. A question, never applied by itself.
private struct GuessCard: View {
    let prompt: (question: String, reason: String)
    let onYes: () async -> Void
    let onNo: () -> Void
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(prompt.question)
                .font(Theme.body(16, weight: .semibold)).leading(16, 1.35)
                .foregroundStyle(Theme.foreground)
            Text(prompt.reason)
                .font(Theme.body(14)).leading(14, 1.5)
                .foregroundStyle(Theme.muted)
                .padding(.top, 4)
            HStack(spacing: 6) {
                SessionSunsetButton(title: "Yes", disabled: busy) {
                    busy = true
                    Task { await onYes(); busy = false }
                }
                SessionOutlineButton(title: "No", horizontal: 22, disabled: busy, action: onNo)
            }
            .padding(.top, 10)
        }
        .padding(.horizontal, 18).padding(.vertical, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .sessionGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }
}

// MARK: - The name I was not sure about

/// One inline card for the lowest-confidence word in the transcript, with what it may have meant. A
/// choice corrects every line that doubted that word and puts it in Vocabulary; the card is then
/// replaced by one confirming line.
private struct DoubtCard: View {
    @ObservedObject var model: SessionModel
    let session: SessionView

    @State private var suggestions: SessionLineSuggestions?
    @State private var fixedWith: String?
    @State private var busy = false

    private var doubt: SessionLogic.Doubt? { SessionLogic.pickDoubt(session.lines) }

    var body: some View {
        Group {
            if let fixedWith {
                Text(SessionLogic.fixedConfirmation(fixedWith))
                    .font(Theme.serif(16)).italic()
                    .foregroundStyle(Theme.cyan)
                    .padding(.top, 28)
                    .transition(.opacity)
            } else if let doubt, let options = suggestions?.options, !options.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    Text(SessionLogic.doubtPrompt(doubt))
                        .font(Theme.body(14)).leading(14, 1.5)
                        .foregroundStyle(Theme.muted)
                    SessionFlow(spacing: 6) {
                        ForEach(options, id: \.self) { option in
                            Button {
                                guard !busy else { return }
                                busy = true
                                Task {
                                    if await model.fixDoubt(doubt, heard: suggestions?.heard, choice: option) {
                                        withAnimation(.easeOut(duration: 0.2)) { fixedWith = option }
                                    }
                                    busy = false
                                }
                            } label: {
                                Text(option)
                                    .font(Theme.body(14, weight: .semibold))
                                    .foregroundStyle(Theme.foreground)
                                    .padding(.horizontal, 14)
                                    .frame(minHeight: 44)
                                    .overlay(Capsule().strokeBorder(SessionStyle.outline, lineWidth: 0.5))
                                    .contentShape(Capsule())
                            }
                            .sessionPress()
                            .disabled(busy)
                            .opacity(busy ? 0.5 : 1)
                        }
                    }
                    .padding(.top, 10)
                }
                .padding(.horizontal, 18).padding(.vertical, 16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .sessionGlass(RoundedRectangle(cornerRadius: 18, style: .continuous))
                .padding(.top, 28)
                .transition(.opacity)
            }
        }
        .task(id: doubt?.lineId) {
            suggestions = nil
            guard let id = doubt?.lineId else { return }
            suggestions = await model.lineSuggestions(lineId: id)
        }
    }
}

// MARK: - Quotes

/// The lines saved from the transcript, in the order they were said. Tap one to hear it in the
/// transcript; Remove drops it. Nothing shows until a line has been saved.
private struct QuotesSection: View {
    @ObservedObject var model: SessionModel

    var body: some View {
        if !model.quotes.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SessionSectionLabel(text: "Quotes").padding(.top, 32)
                ForEach(model.quotes, id: \.id) { quote in
                    VStack(spacing: 0) {
                        SessionRule()
                        HStack(alignment: .top, spacing: 12) {
                            Button { model.jumpTo(quote.startSeconds) } label: {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text("\u{201C}\(quote.text)\u{201D}")
                                        .font(Theme.serif(18)).italic()
                                        .leading(18, 1.45)
                                        .foregroundStyle(Theme.foreground)
                                        .fixedSize(horizontal: false, vertical: true)
                                        .multilineTextAlignment(.leading)
                                    Text([quote.speakerName, SessionLogic.formatMoment(quote.startSeconds)]
                                        .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " \u{00B7} "))
                                        .font(Theme.mono(12))
                                        .foregroundStyle(Theme.dim)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityHint("Plays it in the transcript")

                            Button { Task { await model.removeQuote(quote) } } label: {
                                Image(systemName: "xmark")
                                    .font(.system(size: 12))
                                    .foregroundStyle(Theme.dim)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove quote")
                        }
                        .padding(.vertical, 6)
                    }
                }
            }
        }
    }
}
