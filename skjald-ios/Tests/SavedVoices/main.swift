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

if failures == 0 { print("saved voices: all passed") }
exit(failures == 0 ? 0 : 1)
