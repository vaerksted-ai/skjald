import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}
typealias V = (id: String, name: String, named: Bool, lines: Int)

let all: [V] = [
    ("a", "Mette", true, 40), ("b", "Jonas", true, 90), ("c", "Speaker 3", false, 70),
    ("me", "Me", true, 500), ("d", "mette", true, 10), ("e", "Anna", true, 5), ("f", " ", true, 3),
]

let c = SavedVoices.choices(all: all, inMeeting: ["e"], meId: "me")
check(c.map(\.name) == ["Jonas", "Mette"], "named voices only, not in the meeting, not Me, one per name, most lines first (\(c.map(\.name)))")
check(c.first { $0.name == "Mette" }?.id == "a", "a person saved twice keeps the voice with more lines")
check(!c.contains { $0.id == "c" }, "a placeholder is not a saved person")
check(!c.contains { $0.id == "me" }, "the owner's own voice is not offered")
check(!c.contains { $0.id == "e" }, "a voice already in this meeting is not offered")
check(!c.contains { $0.id == "f" }, "an empty name is not a person")
check(SavedVoices.choices(all: [], inMeeting: [], meId: "me").isEmpty, "nothing saved, nothing offered")

let many: [V] = (0..<30).map { ("v\($0)", "Person \($0)", true, $0) }
let capped = SavedVoices.choices(all: many, inMeeting: [], meId: "me", limit: 5)
check(capped.count == 5 && capped.first?.name == "Person 29", "capped, most lines first")

let ties: [V] = [("x", "Zed", true, 5), ("y", "Abe", true, 5)]
check(SavedVoices.choices(all: ties, inMeeting: [], meId: "me").map(\.name) == ["Abe", "Zed"], "equal lines: by name")

let sl = VoiceNaming.options(saved: c, suggestion: (id: "a", name: "Mette"))
check(sl.first?.person.id == "a" && sl.first?.soundsLike == true && sl.count == c.count, "the matched person leads and is tagged")
let sl2 = VoiceNaming.options(saved: c, suggestion: (id: "zz", name: "Kim"))
check(sl2.first?.person.name == "Kim" && sl2.count == c.count + 1, "a match missing from the list is added")
check(VoiceNaming.options(saved: c, suggestion: nil).allSatisfy { !$0.soundsLike }, "no match, no tag")
check(VoiceNaming.step(done: 0, total: 3) == "Voice 1 of 3" && VoiceNaming.step(done: 0, total: 1) == nil, "step shows only for several voices")
check(VoiceNaming.whoNote(unnamed: 1, linkedTitle: nil).hasPrefix("1 voice needs"), "one voice note")
check(VoiceNaming.whoNote(unnamed: 2, linkedTitle: nil) == "2 voices need names. Tap one to start.", "many voices note")
check(VoiceNaming.sampleLabel(seconds: 8, playing: false) == "Hear a line \u{00B7} 0:08" && VoiceNaming.sampleLabel(seconds: 8, playing: true) == "Playing", "sample label")
check(VoiceNaming.outcomeTabLabel(ticked: 1, total: 3) == "Outcome 1/3" && VoiceNaming.outcomeTabLabel(ticked: 0, total: 3) == "Outcome", "tab label")
check(VoiceNaming.notesLine(count: 1) == "Written with your note. See them" && VoiceNaming.notesLine(count: 2) == "Written with your 2 notes. See them" && VoiceNaming.notesLine(count: 0) == nil, "notes line")

if failures == 0 { print("saved voices: all passed") }
exit(failures == 0 ? 0 : 1)
