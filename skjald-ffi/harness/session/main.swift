import Foundation

// Exercises the session workstream from Swift against the Rust core: the FFI calls
// (session, voices, corrections, notes, title, tags, delete) and the screen's pure rules
// (skjald-ios/Sources/Features/Session/SessionLogic.swift). Driven by scripts/test-session-swift.sh,
// which seeds the database between the two modes. Not part of any app.

var failures = 0
func check(_ condition: Bool, _ message: String) {
    print(condition ? "ok   - \(message)" : "FAIL - \(message)")
    if !condition { failures += 1 }
}

let path = CommandLine.arguments[1]
let mode = CommandLine.arguments[2]

do {
    let core = try await openCore(dbPath: path)
    if mode == "init" {
        print("opened")
        exit(0)
    }

    // MARK: The session as the screen loads it
    var s = try await core.session(meetingId: "s1")
    check(s.title == "Budget review", "title")
    check(s.lines.count == 3, "three lines")
    check(s.lines[0].speakerName == "Me", "the recording person's line is named Me")
    check(s.lines[1].lowConfidence && s.lines[1].uncertainWord == "Bergman", "an uncertain word is marked")
    check(s.lines[1].uncertainStart == 13 && s.lines[1].uncertainEnd == 20, "uncertain range")
    check(s.lines[2].confidence == nil && !s.lines[2].lowConfidence, "no confidence means not low")
    check(s.outcome.status == "completed", "outcome status")
    check(s.outcome.summary == "Scope for Q3 was cut to two things.", "summary: \(s.outcome.summary)")
    check(s.outcome.decisions.count == 2 && s.outcome.decisions[0].t == 1274, "decisions with a moment")
    check(s.outcome.actions.count == 2 && s.outcome.actions[0].owner == "Mette", "action owner split off")
    check(s.notes.count == 1 && s.notes[0].text == "Ask about the budget", "typed note")
    check(s.markers == [12.0] && s.gaps.count == 1 && s.gaps[0].reason == "call", "markers and gaps")
    check(s.consent?.region == "DK" && s.consent?.participants.count == 2, "consent")
    check(s.calendarEvent?.attendees == ["Mette Hansen"], "calendar attendees")
    check(s.speakers.map(\.id) == ["speaker-me", "sp1", "sp2"], "speakers in order of appearance")

    // MARK: Where it was written
    // s1 is seeded with no stored processed_on and nothing pointing at Skjald Cloud: the core can say the
    // work stayed on the phone, so the Outcome tab shows ON DEVICE.
    check(s.processedOn == "device", "an unstamped meeting with no cloud trace reads device: \(String(describing: s.processedOn))")
    check(SessionLogic.processedOnTag(s.processedOn) == "ON DEVICE", "device reads ON DEVICE")
    check(SessionLogic.processedOnTag("cloud") == "CLOUD", "cloud reads CLOUD")
    check(SessionLogic.processedOnTag(nil) == nil && SessionLogic.processedOnTag("") == nil && SessionLogic.processedOnTag("mac") == nil, "no known answer shows no tag")

    // MARK: Rules on top of it
    let rows = SessionLogic.transcriptRows(lines: s.lines, gaps: s.gaps)
    check(rows.count == 4, "three lines and one gap")
    if case .gap(_, let label) = rows[2] { check(label == "Gap \u{00B7} 1 min 40 \u{00B7} call", "gap row label: \(label)") } else { check(false, "gap sits before the third line") }
    let doubt = SessionLogic.pickDoubt(s.lines)
    check(doubt?.word == "Bergman" && doubt?.lineId == "l1", "the doubt is the low-confidence word")
    check(doubt.map(SessionLogic.doubtPrompt) == "One name I was not sure about at 00:05. Did you mean", "doubt prompt")
    check(SessionLogic.applyChoice("I spoke with Bergman about it", replacing: [nil, "Bergman"], choice: "Bergmann") == "I spoke with Bergmann about it", "applyChoice")
    check(SessionLogic.applyChoice("Bergmanns and bergman.", replacing: ["Bergman"], choice: "X") == "Bergmanns and X.", "applyChoice only whole words, any case")
    check(SessionLogic.applyChoice("nothing here", replacing: ["Bergman"], choice: "X") == "nothing here", "applyChoice leaves rewritten text")
    check(SessionLogic.formatMoment(3723) == "1:02:03" && SessionLogic.formatMoment(-1) == "" && SessionLogic.formatMoment(65) == "01:05", "formatMoment")
    check(SessionLogic.shareLabel(0.426) == "43%", "shareLabel")
    check(SessionLogic.lineAction(s.lines[1]) == "Check" && SessionLogic.lineAction(s.lines[0]) == "Edit", "Check/Edit")
    check(SessionLogic.uncertainNote(confidence: 0.31, heard: "Bergman", hasOptions: true, picked: false) == "Low confidence \u{00B7} 31%. It heard \u{201C}Bergman\u{201D}. Did it mean one of these?", "uncertain note")
    let plan = SessionLogic.planCorrection(
        originalText: "a", originalSpeakerId: "sp1",
        result: .init(text: "a", speakerId: "sp2", everyLineFromVoice: true, addToVocabulary: nil), speakers: s.speakers)
    check(plan.renameVoice == .init(speakerId: "sp1", name: "Speaker 2") && plan.edit == nil, "speaker change for every line renames the voice")
    let plan2 = SessionLogic.planCorrection(
        originalText: "a", originalSpeakerId: "sp1",
        result: .init(text: "b", speakerId: "sp1", everyLineFromVoice: true, addToVocabulary: true), speakers: s.speakers)
    check(plan2.renameVoice == nil && plan2.edit == .init(text: "b", speakerId: nil, addToVocabulary: true), "text change is its own overlay")

    // MARK: Voices and names
    var voices = try await core.sessionVoices(meetingId: "s1")
    check(voices.count == 2 && !voices[0].named, "two unnamed voices")
    let guess = SessionLogic.singleGuest(
        speakers: [SessionSpeaker(id: "speaker-me", name: "Me"), SessionSpeaker(id: "sp1", name: "Speaker 1")],
        voices: voices, attendees: s.calendarEvent?.attendees)
    check(guess?.name == "Mette Hansen" && guess?.voiceId == "sp1", "single guest guess")
    check(SessionLogic.nameSuggestions(attendees: ["Mette Hansen", "You", "mette hansen"], voices: voices, renamingId: "sp1") == ["Mette Hansen"], "name suggestions")
    let named = try await core.nameVoice(speakerId: "sp1", name: "Mette")
    check(named == "Mette", "nameVoice")
    do { _ = try await core.nameVoice(speakerId: "speaker-me", name: "X"); check(false, "the Me voice keeps its name") } catch { check(true, "the Me voice keeps its name") }
    let merged = try await core.renameSpeaker(meetingId: "s1", speakerId: "sp2", displayName: "mette")
    check(merged.merged && merged.speakerId == "sp1", "renaming to an existing name merges")
    voices = try await core.sessionVoices(meetingId: "s1")
    check(voices.count == 1 && voices[0].name == "Mette" && voices[0].lines == 2, "after the merge one voice has both lines")

    // MARK: Corrections
    let suggestions = try await core.lineSuggestions(meetingId: "s1", lineId: "l1")
    check(suggestions.heard == "Bergman", "line suggestions report what was heard")
    let edit = try await core.editTranscriptLine(meetingId: "s1", lineId: "l1", text: "I spoke with Bergmann about the price band.", speakerId: nil, addToVocabulary: true)
    check(edit?.text == "I spoke with Bergmann about the price band.", "the correction is stored")
    s = try await core.session(meetingId: "s1")
    check(s.lines[1].edited && !s.lines[1].lowConfidence && s.lines[1].uncertainWord == nil, "a corrected line is no longer flagged")
    check(SessionLogic.pickDoubt(s.lines) == nil, "no doubt left")
    check(s.correctedWords == 1, "one word corrected in the meeting is counted")
    check(SessionLogic.correctedWordsLine(s.correctedWords) == "1 word corrected in this meeting.", "the count line says 1 word")
    check(SessionLogic.correctedWordsLine(0) == nil && SessionLogic.correctedWordsLine(3) == "3 words corrected in this meeting.", "no line for none, plural for more")
    let back = try await core.editTranscriptLine(meetingId: "s1", lineId: "l1", text: "I spoke with Bergman about the price band.", speakerId: nil, addToVocabulary: false)
    check(back == nil, "restoring the original removes the correction")
    s = try await core.session(meetingId: "s1")
    check(s.correctedWords == 0, "a restored line no longer counts")

    // MARK: Notes, title, tags, opened
    let note = try await core.addSessionNote(meetingId: "s1", text: "Follow up Friday")
    check(note.t == -1 && SessionLogic.formatMoment(note.t) == "", "a note added afterwards has no moment")
    do { _ = try await core.addSessionNote(meetingId: "s1", text: "  "); check(false, "empty note refused") } catch { check(true, "empty note refused") }
    try await core.saveMeetingTitle(meetingId: "s1", title: "  Q3 budget  ")
    do { try await core.saveMeetingTitle(meetingId: "s1", title: " "); check(false, "empty title refused") } catch { check(true, "empty title refused") }
    _ = try await core.createTag(name: "Finance")
    let tag = try await core.setMeetingTag(meetingId: "s1", tag: "finance")
    check(tag?.name == "Finance", "tag keeps its stored casing")
    let rules = try await core.tagRules()
    check(SessionLogic.tagRuleLine(tag: "Finance", rules: rules) == "Finance sends its outcome to Ledger on its own. Change that under Destinations.", "tag rule line: \(String(describing: SessionLogic.tagRuleLine(tag: "Finance", rules: rules)))")
    check(SessionLogic.tagRuleLine(tag: "Hiring", rules: rules) == "Nothing is sent for Hiring unless you tap Send. A new tag starts with no rule.", "tag without a rule")
    try await core.markMeetingOpened(meetingId: "s1")
    s = try await core.session(meetingId: "s1")
    check(s.title == "Q3 budget" && s.tag == "Finance" && s.notes.count == 2, "title, tag and notes are reloaded")
    check(s.ruleDestination == "Ledger" && s.sendTarget?.name == "Ledger", "the tag's rule is the send target")
    check((try await core.listTags()).map(\.name).contains("Finance"), "tag list")
    _ = try await core.setMeetingTag(meetingId: "s1", tag: nil)

    // MARK: Quotes
    let later = try await core.quoteSave(meetingId: "s1", lineId: "l2", startSeconds: 130, endSeconds: 132, speakerName: "Speaker 2", text: "Sounds good.")
    let earlier = try await core.quoteSave(meetingId: "s1", lineId: "l0", startSeconds: 0, endSeconds: 5, speakerName: nil, text: "  Welcome everyone, let us start.  ")
    let saved = try await core.quoteList(meetingId: "s1")
    check(saved.map(\.id) == [earlier.id, later.id], "quotes come back in the order they were said")
    check(saved.first?.text == "Welcome everyone, let us start." && saved.first?.speakerName == nil, "a quote keeps trimmed text and no speaker")
    do { _ = try await core.quoteSave(meetingId: "s1", lineId: nil, startSeconds: 9, endSeconds: 3, speakerName: nil, text: "x"); check(false, "a backwards quote is refused") } catch { check(true, "a backwards quote is refused") }
    check(try await core.quoteDelete(id: later.id), "a quote can be removed")
    check(try await core.quoteDelete(id: later.id) == false, "removing it twice finds nothing")
    check((try await core.quoteList(meetingId: "s1")).count == 1, "one quote left")

    // MARK: Delete
    try await core.deleteMeeting(meetingId: "s1")
    check((try await core.quoteList(meetingId: "s1")).isEmpty, "deleting a session deletes its quotes")
    do { _ = try await core.session(meetingId: "s1"); check(false, "a deleted session is gone") } catch { check(true, "a deleted session is gone") }
    do { try await core.deleteMeeting(meetingId: "s1"); check(false, "deleting twice fails") } catch { check(true, "deleting twice fails") }
} catch {
    print("FAIL - unexpected error: \(error)")
    exit(1)
}

print(failures == 0 ? "ALL OK" : "\(failures) FAILED")
exit(failures == 0 ? 0 : 1)
