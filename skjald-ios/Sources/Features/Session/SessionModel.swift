import SwiftUI

enum SessionTab: String, CaseIterable {
    case outcome, transcript, notes

    var label: String {
        switch self {
        case .outcome: return "Outcome"
        case .transcript: return "Transcript"
        case .notes: return "Notes"
        }
    }
}

/// The line the "Correct a line" sheet is editing (lineCorrection.ts `EditTarget`).
struct SessionEditTarget: Identifiable, Equatable {
    let lineId: String
    let t: Double?
    let speakerId: String?
    let text: String
    let confidence: Float?
    let lowConfidence: Bool
    let uncertainWord: String?

    var id: String { lineId }

    init(_ line: SessionLine) {
        lineId = line.id
        t = line.t
        speakerId = line.speakerId
        text = line.text
        confidence = line.confidence
        lowConfidence = line.lowConfidence
        uncertainWord = line.uncertainWord
    }
}

/// A short message over the screen (the web app's sonner toasts).
struct SessionToast: Equatable, Identifiable {
    let id = UUID()
    var title: String
    var detail: String?
    var isError = true
    var isLoading = false
}

/// Everything the Session screen shares: the session and its refresh while the outcome is being
/// written, the tab, tags, the correct-a-line flow, writing the outcome again, and deleting. The
/// view owns only its chrome (useSessionScreen.ts is the spec).
@MainActor
final class SessionModel: ObservableObject {
    let sessionId: String

    @Published private(set) var session: SessionView?
    @Published private(set) var error: String?
    @Published var tab: SessionTab
    @Published var focusLine: String?
    @Published private(set) var tags: [String] = []
    @Published private(set) var rules: [SessionTagRule] = []
    @Published private(set) var voices: [SessionVoice] = []
    /// Lines saved as quotes, in the order they were said.
    @Published private(set) var quotes: [SessionQuote] = []
    @Published var tagOpen = false
    @Published var editing: SessionEditTarget?
    @Published var renaming = false
    /// The voice whose "Who is this?" card is open.
    @Published var renamingVoice: SessionVoice?
    /// The people already saved (named in other meetings) that this meeting's voices can be assigned to.
    @Published private(set) var savedVoices: [SavedVoiceChoice] = []
    /// Voices in this meeting that sound like a saved person; the screen asks "Is this {name}?".
    @Published private(set) var voiceSuggestions: [VoiceSuggestionRecord] = []
    @Published var reprocessOpen = false
    @Published var deleteAsked = false
    /// Transcribing the recording again, before the outcome is written again.
    @Published private(set) var reprocessing: String?
    /// "Transcribe the rest" is offered (the processing record says the transcript stopped early).
    @Published private(set) var partial = false
    /// Settings > Professional use. While it is off the screen shows nothing of the person or case or the review mark.
    @Published private(set) var professionalUse = false
    /// A sensitive meeting stays covered until Face ID or the passcode says yes; it is covered again when the app goes to the background.
    @Published private(set) var unlocked = false
    @Published private(set) var unlocking = false
    private var promptOnReturn = false
    @Published var toast: SessionToast?
    /// Where the "Who is this?" flow stands: voices named so far out of the unnamed ones when it opened.
    @Published var voiceFlow = (done: 0, total: 0)
    /// The italic line after the last voice was named (or merged), shown on the Outcome tab.
    @Published var voiceMessage: String?
    /// The global "Remember voices" setting (Settings > Privacy > Voices): the core has no per-voice flag.
    @Published private(set) var rememberVoices = true
    let link = SessionCalendarLinkModel()

    /// The meeting is marked sensitive (Professional use is on) and has not been unlocked yet.
    var covered: Bool { (session?.sensitive ?? false) && !unlocked }

    func unlock() async {
        guard covered, !unlocking else { return }
        unlocking = true
        defer { unlocking = false }
        if await SensitiveLock.unlock(reason: "Open this sensitive meeting") { unlocked = true }
    }

    /// The app went to the background: cover again, and ask when it comes back.
    func lock() {
        guard session?.sensitive ?? false else { return }
        unlocked = false
        promptOnReturn = true
    }

    func unlockIfWaiting() async {
        guard promptOnReturn else { return }
        promptOnReturn = false
        await unlock()
    }

    /// The other attendees to offer as names: the event this meeting is linked to here, else the core's.
    var inviteAttendees: [String]? {
        if let linked = link.linked, !linked.attendees.isEmpty { return linked.attendees }
        return session?.calendarEvent?.attendees
    }

    let audio = SessionAudio()

    /// Set by the screen: the open core and a way to refresh the Home list.
    var coreProvider: (() async throws -> SkjaldCore)?
    var refreshHome: () async -> Void = {}
    var actions: OutcomeActions { OutcomeActions.current }

    private var pollTask: Task<Void, Never>?
    private var eventsTask: Task<Void, Never>?
    private var toastTask: Task<Void, Never>?

    init(sessionId: String, initialTab: SessionTab = .outcome, focusLineId: String? = nil) {
        self.sessionId = sessionId
        self.tab = initialTab
        self.focusLine = focusLineId
        link.toast = { [weak self] title, detail in self?.showToast(title, detail: detail, isError: false) }
    }

    deinit {
        pollTask?.cancel()
        eventsTask?.cancel()
    }

    private func message(_ error: Error) -> String {
        if let e = error as? SkjaldError, case .Failed(let message) = e { return message }
        return String(describing: error)
    }

    func showToast(_ title: String, detail: String? = nil, isError: Bool = true) {
        let t = SessionToast(title: title, detail: detail, isError: isError)
        toast = t
        toastTask?.cancel()
        toastTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            if !Task.isCancelled, self?.toast?.id == t.id { self?.toast = nil }
        }
    }

    // MARK: Loading

    /// First load: the session, tags, the tag rules, the voices; marks it opened; follows the core's events.
    func start() async {
        _ = await load()
        await migrateLegacyTicks()
        await loadTags()
        if let core = try? await coreProvider?() {
            try? await core.markMeetingOpened(meetingId: sessionId)
            if let info = try? await core.processingInfo(meetingId: sessionId) { partial = info.partial }
        }
        subscribe()
    }

    @discardableResult
    func load() async -> Bool {
        guard let core = try? await coreProvider?() else { return false }
        do {
            let loaded = try await core.openedSession(sessionId)
            session = loaded.session
            voices = loaded.voices
            await loadSavedVoices(core)
            voiceSuggestions = await core.voiceSuggestions(meetingId: sessionId)
            if let saved = try? await core.quoteList(meetingId: sessionId) { quotes = saved }
            rememberVoices = core.rememberVoices()
            professionalUse = await core.professionalUse()
            await link.refresh(session: loaded.session)
            error = nil
            audio.load(path: loaded.session.audioPath, fallbackDuration: loaded.session.duration ?? 0)
            managePolling()
            return true
        } catch {
            self.error = message(error)
            return false
        }
    }

    func loadTags() async {
        guard let core = try? await coreProvider?() else { return }
        if let list = try? await core.listTags() { tags = list.map(\.name) }
        if let rules = try? await core.tagRules() { self.rules = rules }
    }

    /// The saved people to offer in the naming dialog (see `SavedVoices`).
    private func loadSavedVoices(_ core: SkjaldCore) async {
        guard let all = try? await core.settingsVoices() else { return }
        savedVoices = SavedVoices.choices(
            all: all.map { (id: $0.id, name: $0.name, named: $0.named, lines: Int($0.lines)) },
            inMeeting: Set(voices.map(\.id)),
            meId: sessionMeSpeakerId
        )
    }

    /// "Yes, this is {name}" to a suggestion: the voice becomes the saved person.
    func acceptVoiceSuggestion(_ suggestion: VoiceSuggestionRecord) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.assignToKnownVoice(meetingId: sessionId, speakerId: suggestion.speakerId, knownSpeakerId: suggestion.knownSpeakerId)
            await load()
            showToast("This is \(suggestion.name)")
        } catch {
            showToast("The voice could not be assigned", detail: message(error))
        }
    }

    /// "This is a person I have already saved": the meeting's voice becomes the saved person (every line moves over), and the saved voice
    /// print learns from this meeting, so the next one is more likely to recognise them.
    @discardableResult
    func assignToSavedVoice(_ voice: SessionVoice, to saved: SavedVoiceChoice) async -> Bool {
        guard voice.id != saved.id, voice.id != sessionMeSpeakerId, let core = try? await coreProvider?() else { return false }
        do {
            _ = try await core.assignToKnownVoice(meetingId: sessionId, speakerId: voice.id, knownSpeakerId: saved.id)
            await load()
            return true
        } catch {
            showToast("The voice could not be assigned", detail: message(error))
            return false
        }
    }

    func reloadVoices() async {
        guard let core = try? await coreProvider?() else { return }
        if let list = try? await core.sessionVoices(meetingId: sessionId) { voices = list }
    }

    /// While the outcome is being written, pick it up when it lands (every 3 s, as the web does).
    private func managePolling() {
        if session?.outcome.status == "pending" {
            guard pollTask == nil else { return }
            pollTask = Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 3_000_000_000)
                    if Task.isCancelled { break }
                    await self?.load()
                    await self?.refreshHome()
                }
            }
        } else {
            pollTask?.cancel()
            pollTask = nil
        }
    }

    /// The core pushes `outcome-written`, `outcome-failed` and `retranscription-*`; polling is the fallback.
    private func subscribe() {
        guard eventsTask == nil else { return }
        let id = sessionId
        eventsTask = Task { [weak self] in
            for await event in CoreEvents.shared.stream() {
                guard let self, !Task.isCancelled else { return }
                guard let object = try? JSONSerialization.jsonObject(with: Data(event.payloadJSON.utf8)) as? [String: Any],
                      (object["meetingId"] as? String ?? object["meeting_id"] as? String) == id else { continue }
                await self.handle(event.name, payload: object)
            }
        }
    }

    private func handle(_ name: String, payload: [String: Any]) async {
        switch name {
        case "outcome-written":
            await load(); await refreshHome()
        case "outcome-failed":
            await load(); await refreshHome()
        case "diarization-complete", "diarization-error":
            // Who spoke finished (it runs by itself after Stop and after an import): the lines
            // now carry their speakers.
            await load()
        case "retranscription-progress":
            if reprocessing != nil {
                let text = payload["message"] as? String ?? "Transcribing again\u{2026}"
                reprocessing = text
                toast = SessionToast(title: text, isError: false, isLoading: true)
            }
        case "retranscription-complete":
            guard reprocessing != nil else { return }
            reprocessing = nil
            toast = nil
            await load()
            await writeOutcome()
        case "retranscription-error":
            guard reprocessing != nil else { return }
            reprocessing = nil
            toast = nil
            let reason = payload["error"] as? String
            diagNote(category: "session", message: "transcribe again failed: \(reason ?? "")")
            showToast("The recording could not be transcribed again", detail: reason.map { FailureText.clause($0) })
        default:
            break
        }
    }

    // MARK: Tabs

    func changeTab(_ next: SessionTab) {
        focusLine = nil
        tab = next
        // The player lives on the Transcript tab; do not leave it playing unseen.
        if next != .transcript { audio.pause() }
    }

    /// Opens a moment in the transcript and plays it.
    func jumpTo(_ t: Double) {
        tab = .transcript
        audio.playFrom(t)
    }

    // MARK: Outcome

    func writeOutcome() async {
        do { try await actions.writeOutcome(sessionId, nil) } catch { showToast(message(error)) }
        await load()
        await refreshHome()
    }

    /// Opens the "Transcribe again" sheet: the language to listen for, then go.
    func reprocess() {
        guard session?.audioPath != nil, session?.folderPath != nil, reprocessing == nil else { return }
        reprocessOpen = true
    }

    /// Transcribes the whole recording again in `chosen` (a language code, or auto), then writes the
    /// outcome again (when `retranscription-complete` arrives). The choice is for this run only.
    func startReprocess(language chosen: String) async {
        reprocessOpen = false
        guard session?.audioPath != nil, session?.folderPath != nil, reprocessing == nil else { return }
        let language: String? = chosen == "auto" ? nil : chosen
        reprocessing = "Transcribing again\u{2026}"
        toast = SessionToast(title: "Transcribing again\u{2026}", isError: false, isLoading: true)
        do {
            try await actions.retranscribe(sessionId, language)
        } catch {
            reprocessing = nil
            toast = nil
            showToast("The recording could not be transcribed again", detail: message(error))
        }
    }

    /// "Transcribe the rest": appends only the audio the transcript is missing.
    func transcribeRest() async {
        do {
            try await actions.transcribeRest(sessionId)
            partial = false
        } catch {
            showToast("The recording could not be transcribed", detail: message(error))
        }
        await load()
    }

    // MARK: Title, tag, delete

    /// Saves a new title. An empty or unchanged one is dropped; the old title stays.
    func rename(to next: String) async {
        renaming = false
        let title = next.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let session, !title.isEmpty, title != session.title, let core = try? await coreProvider?() else { return }
        do {
            try await core.saveMeetingTitle(meetingId: sessionId, title: title)
            SyncModel.shared.edited()
            await load()
            await refreshHome()
        } catch {
            showToast("The title could not be saved", detail: message(error))
        }
    }

    /// Starts renaming from the menu: the title lives on the Outcome tab, so go there first.
    func startRename() {
        changeTab(.outcome)
        renaming = true
    }

    // MARK: To-do ticks

    /// Ticks an action off, or clears it. The tick is stored in the core (it survives "Write it up
    /// again" and reaches Copy and the exports); the session on screen is patched in place so the
    /// row answers at once, and the next load agrees with it.
    func setTick(_ item: SessionOutcomeItem, done: Bool) async {
        guard let core = try? await coreProvider?() else { return }
        patchTick(item.id, done: done)
        do {
            try await core.outcomeSetTick(meetingId: sessionId, itemKey: item.id, done: done)
            SyncModel.shared.edited()
        } catch {
            patchTick(item.id, done: !done)
            showToast("The tick could not be saved", detail: message(error))
        }
    }

    private func patchTick(_ key: String, done: Bool) {
        guard var current = session else { return }
        current.outcome.actions = current.outcome.actions.map { item in
            var next = item
            if item.id == key { next.done = done }
            return next
        }
        session = current
    }

    /// Where the earlier builds kept the ticks: per device, a JSON array of indices into the actions.
    static func legacyTicksKey(_ sessionId: String) -> String { "skjald.actions-done.\(sessionId)" }

    /// Moves the ticks an earlier build kept in UserDefaults into the core, once: each index is
    /// mapped onto the action now at that position, written, and the key deleted. Left alone while
    /// the session has no actions yet (an outcome may still be on its way), so nothing is lost.
    func migrateLegacyTicks() async {
        let key = Self.legacyTicksKey(sessionId)
        let defaults = UserDefaults.standard
        guard let session, !session.outcome.actions.isEmpty, defaults.object(forKey: key) != nil else { return }
        let raw = defaults.data(forKey: key) ?? defaults.string(forKey: key)?.data(using: .utf8) ?? Data()
        let indices = (try? JSONDecoder().decode([Int].self, from: raw)) ?? []
        let keys = SessionLogic.legacyTickKeys(indices: indices, actions: session.outcome.actions)
        guard let core = try? await coreProvider?() else { return }
        for itemKey in keys {
            guard (try? await core.outcomeSetTick(meetingId: sessionId, itemKey: itemKey, done: true)) != nil else { return }
        }
        defaults.removeObject(forKey: key)
        if !keys.isEmpty { await load() }
    }

    /// Files the meeting under a person or case; blank clears it. Local to the device, so no sync mark.
    func setSubject(_ text: String) async {
        let next = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let session, next != (session.subject ?? ""), let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.setMeetingSubject(meetingId: sessionId, subject: next.isEmpty ? nil : next)
            await load()
            await refreshHome()
        } catch {
            showToast("The person or case could not be saved", detail: message(error))
        }
    }

    /// Marks the write-up Reviewed, or back to Draft.
    func setReviewed(_ reviewed: Bool) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.setMeetingReviewed(meetingId: sessionId, reviewed: reviewed)
            await load()
        } catch {
            showToast("The review mark could not be saved", detail: message(error))
        }
    }

    /// Marks the meeting sensitive, or takes the mark off. The person who just set it is already inside, so it is not asked again now.
    func setSensitive(_ sensitive: Bool) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.setMeetingSensitive(meetingId: sessionId, sensitive: sensitive)
            unlocked = true
            await load()
            await refreshHome()
        } catch {
            showToast("The sensitive mark could not be saved", detail: message(error))
        }
    }

    func pickTag(_ tag: String?) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            if let tag { _ = try await core.createTag(name: tag) }
            _ = try await core.setMeetingTag(meetingId: sessionId, tag: tag)
            SyncModel.shared.edited()
            tagOpen = false
            await load()
            await loadTags()
            await refreshHome()
        } catch {
            showToast(message(error))
        }
    }

    /// Deletes the meeting; the caller leaves the screen when this returns true.
    func deleteMeeting() async -> Bool {
        guard let core = try? await coreProvider?() else { return false }
        do {
            audio.stop()
            try await core.deleteMeeting(meetingId: sessionId)
            // The device-side calendar link (title, attendees) goes with the meeting.
            SessionCalendarSeam.current.persistLink(sessionId, nil)
            SyncModel.shared.edited()
            await refreshHome()
            return true
        } catch {
            showToast("The meeting could not be deleted", detail: message(error))
            return false
        }
    }

    // MARK: Quotes

    /// Saves a transcript line as a quote. `end` is where the next line starts, so the quote spans what was said.
    func saveQuote(_ line: SessionLine, end: Double?) async {
        guard let core = try? await coreProvider?() else { return }
        let start = line.t ?? 0
        do {
            _ = try await core.quoteSave(
                meetingId: sessionId, lineId: line.id, startSeconds: start, endSeconds: max(start, end ?? start),
                speakerName: line.speakerName, text: line.text
            )
            quotes = try await core.quoteList(meetingId: sessionId)
            showToast("Saved as a quote", isError: false)
        } catch {
            showToast("The quote could not be saved", detail: message(error))
        }
    }

    func removeQuote(_ quote: SessionQuote) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.quoteDelete(id: quote.id)
            quotes.removeAll { $0.id == quote.id }
        } catch {
            showToast("The quote could not be removed", detail: message(error))
        }
    }

    // MARK: Corrections and names

    /// Saves a "Correct a line" result (useSessionScreen.ts `saveEdit`).
    func saveEdit(_ target: SessionEditTarget, result: SessionLogic.EditResult) async {
        guard let session, let original = session.lines.first(where: { $0.id == target.lineId }), let core = try? await coreProvider?() else { return }
        let plan = SessionLogic.planCorrection(originalText: original.text, originalSpeakerId: original.speakerId, result: result, speakers: session.speakers)
        do {
            if let rename = plan.renameVoice {
                _ = try await core.renameSpeaker(meetingId: sessionId, speakerId: rename.speakerId, displayName: rename.name)
            }
            if let edit = plan.edit {
                _ = try await core.editTranscriptLine(
                    meetingId: sessionId, lineId: original.id, text: edit.text, speakerId: edit.speakerId, addToVocabulary: edit.addToVocabulary
                )
            }
            editing = nil
            SyncModel.shared.edited()
            await load()
        } catch {
            showToast("The correction could not be saved", detail: message(error))
        }
    }

    /// Names one voice (or clears its name). A name applies in every meeting the voice is in.
    func nameVoice(_ voice: SessionVoice, name: String) async -> Bool {
        guard let core = try? await coreProvider?() else { return false }
        do {
            _ = try await core.nameVoice(speakerId: voice.id, name: name)
            SyncModel.shared.edited()
            await load()
            return true
        } catch {
            showToast("The name could not be saved", detail: message(error))
            return false
        }
    }

    /// "Same person as...": folds one voice's lines into another in this meeting. The core merges when a
    /// speaker is renamed to the name another speaker here already has, so the target's name is the key.
    func mergeVoice(_ voice: SessionVoice, into target: SessionVoice) async {
        guard voice.id != target.id, target.id != sessionMeSpeakerId, let core = try? await coreProvider?() else { return }
        do {
            _ = try await core.renameSpeaker(meetingId: sessionId, speakerId: voice.id, displayName: target.name)
            SyncModel.shared.edited()
            await load()
            finishNaming(after: voice, message: VoiceNaming.mergedConfirmation(target.name))
        } catch {
            showToast("The voices could not be merged", detail: message(error))
        }
    }

    // MARK: Who is this? (the sheet's flow)

    /// Opens the sheet on `voice`. An unnamed one starts a run through every unnamed voice.
    func openVoice(_ voice: SessionVoice) {
        let unnamed = voices.filter { !$0.named && $0.id != sessionMeSpeakerId }.count
        voiceFlow = (0, voice.named ? 0 : unnamed)
        voiceMessage = nil
        renamingVoice = voice
    }

    func closeVoiceSheet() {
        audio.pause()
        renamingVoice = nil
    }

    /// Names the voice (an empty name clears it), then moves to the next one that has no name.
    func nameVoiceInSheet(_ voice: SessionVoice, name: String) async {
        guard await nameVoice(voice, name: name) else { closeVoiceSheet(); return }
        if name.isEmpty { closeVoiceSheet(); return }
        finishNaming(after: voice, message: VoiceNaming.namedConfirmation(name, remembered: rememberVoices))
    }

    /// "This is {saved person}": the voice becomes them, then on to the next.
    func assignVoice(_ voice: SessionVoice, to person: SavedVoiceChoice) async {
        guard await assignToSavedVoice(voice, to: person) else { closeVoiceSheet(); return }
        finishNaming(after: voice, message: VoiceNaming.namedConfirmation(person.name, remembered: rememberVoices))
    }

    private func finishNaming(after voice: SessionVoice, message: String) {
        audio.pause()
        voiceFlow.done += 1
        // Only a run through unnamed voices moves on; renaming one that already had a name just closes the sheet.
        let next = voiceFlow.total > 0
            ? voices.first { !$0.named && $0.id != sessionMeSpeakerId && $0.id != voice.id }
            : nil
        withAnimation(.easeOut(duration: 0.2)) {
            renamingVoice = next
            voiceMessage = next == nil ? message : nil
        }
    }

    /// The switch in the sheet is the existing Settings > Privacy > Voices one, not a per-voice choice.
    func setRememberVoices(_ on: Bool) async {
        guard let core = try? await coreProvider?() else { return }
        do {
            try core.setRememberVoices(on: on)
            rememberVoices = on
        } catch {
            showToast("The setting could not be saved", detail: message(error))
        }
    }

    /// The doubt card's choice: corrects every line that doubted the word and puts it in Vocabulary.
    /// Returns the confirmation to show, or nil when nothing could be changed.
    func fixDoubt(_ doubt: SessionLogic.Doubt, heard: String?, choice: String) async -> Bool {
        guard let session, let core = try? await coreProvider?() else { return false }
        do {
            var changed = 0
            for line in SessionLogic.linesToFix(session.lines, word: doubt.word) {
                let replacing: [String?] = line.id == doubt.lineId ? [line.uncertainWord, heard] : [line.uncertainWord]
                let text = SessionLogic.applyChoice(line.text, replacing: replacing, choice: choice)
                if text == line.text { continue }
                // `true`: the corrected word goes to Vocabulary, which is what "I will remember it" rests on.
                _ = try await core.editTranscriptLine(meetingId: sessionId, lineId: line.id, text: text, speakerId: nil, addToVocabulary: true)
                changed += 1
            }
            if changed == 0 {
                showToast("I could not find that word in the line any more")
                return false
            }
            SyncModel.shared.edited()
            await load()
            return true
        } catch {
            showToast("The correction could not be saved", detail: message(error))
            return false
        }
    }

    func addNote(_ text: String) async -> Bool {
        guard let core = try? await coreProvider?() else { return false }
        do {
            _ = try await core.addSessionNote(meetingId: sessionId, text: text)
            SyncModel.shared.edited()
            await load()
            return true
        } catch {
            showToast("The note could not be saved", detail: message(error))
            return false
        }
    }

    func lineSuggestions(lineId: String) async -> SessionLineSuggestions? {
        guard let core = try? await coreProvider?() else { return nil }
        return try? await core.lineSuggestions(meetingId: sessionId, lineId: lineId)
    }
}

/// The session and its voices in one core round trip.
struct SessionLoad {
    let session: SessionView
    let voices: [SessionVoice]
}

extension SkjaldCore {
    func openedSession(_ id: String) async throws -> SessionLoad {
        let view = try await self.session(meetingId: id)
        let voices = (try? await sessionVoices(meetingId: id)) ?? []
        return SessionLoad(session: view, voices: voices)
    }
}
