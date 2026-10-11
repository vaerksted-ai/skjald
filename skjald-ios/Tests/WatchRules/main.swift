import Foundation

// The phone-side watch rules (Sources/Features/Watch/WatchRules.swift). Run: scripts/test-watch-logic.sh

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition { failures += 1; print("FAIL (line \(line)): \(message)") }
}

// Ids become file names.
check(WatchRules.isSafeID("3F2A-9c"), "plain token")
check(!WatchRules.isSafeID(""), "empty")
check(!WatchRules.isSafeID("../etc"), "path traversal")
check(!WatchRules.isSafeID("a/b"), "slash")
check(!WatchRules.isSafeID(String(repeating: "a", count: 65)), "too long")

// Chunk metadata.
check(WatchRules.isValidChunkIndex(0), "first chunk")
check(!WatchRules.isValidChunkIndex(-1), "negative")
check(!WatchRules.isValidChunkIndex(2000), "absurd index")
check(WatchRules.chunkFileName(index: 7, pathExtension: "") == "chunk-00007.m4a", "default extension")
check(WatchRules.chunkFileName(index: 12, pathExtension: "aac") == "chunk-00012.aac", "extension kept")
check(WatchRules.chunkIndex(ofFileName: "chunk-00012.m4a") == 12, "index parsed")
check(WatchRules.chunkIndex(ofFileName: "x.txt") == nil, "not a chunk")
check(WatchRules.expectedIndices(list: [3, 1, 1], count: nil) == [1, 3], "list wins, sorted, unique")
check(WatchRules.expectedIndices(list: nil, count: 3) == [0, 1, 2], "older watch: count")
check(WatchRules.expectedIndices(list: nil, count: nil) == nil, "not finished yet")
check(WatchRules.expectedIndices(list: [], count: 0) == nil, "empty is not finished")
check(WatchRules.expectedIndices(list: [5000], count: nil) == nil, "absurd index refused")
let two = ["chunk-00000.m4a", "chunk-00001.m4a"]
check(WatchRules.isComplete(chunkNames: two, indices: [0, 1]), "complete")
check(!WatchRules.isComplete(chunkNames: ["chunk-00000.m4a"], indices: [0, 1]), "incomplete")
check(WatchRules.isComplete(chunkNames: ["chunk-00000.m4a", "chunk-00002.m4a"], indices: [0, 2]), "a gap the watch dropped is fine")
check(!WatchRules.isComplete(chunkNames: two, indices: nil), "no finish message yet waits")
check(!WatchRules.isComplete(chunkNames: two, indices: []), "empty list waits")
check(WatchRules.joinOrder(["chunk-00010.m4a", "x.txt", "chunk-00002.m4a", "chunk-00003.m4a"], indices: [2, 10]) == ["chunk-00002.m4a", "chunk-00010.m4a"], "join order, only wanted")

// What is still waiting in the inbox: whole or in pieces, not acknowledged, safe names only.
let inbox = ["a.m4a", "a.json", "b.chunks", "c.m4a", "c.done", "../x.m4a", "d.chunks", "d.m4a"]
check(WatchRules.pendingIDs(inbox: inbox) == ["a", "b", "d"], "pending \(WatchRules.pendingIDs(inbox: inbox))")

// Settings > Apple Watch.
typealias S = WatchRules.Status
check(!S.none.visible, "no watch hides the row")
check(!S(supported: true, paired: false).visible, "unpaired hides the row")
check(S(supported: true, paired: true).visible, "paired shows the row")
check(!S(supported: false, paired: true).visible, "unsupported hides the row")
check(WatchRules.statusValue(S(paired: false)) == "Not paired", "not paired")
check(WatchRules.statusValue(S(paired: true, installed: false)) == "Not installed", "not installed")
check(WatchRules.statusValue(S(paired: true, installed: true)) == "Paired", "paired")
check(WatchRules.statusDetail(S(paired: false)) == nil, "no detail when unpaired")
check(WatchRules.statusDetail(S(paired: true, installed: false)) == "Open the Watch app on this phone and install Skjald.", "install hint")
check(WatchRules.statusDetail(S(paired: true, installed: true, reachable: true)) == "In range.", "in range")
check(WatchRules.statusDetail(S(paired: true, installed: true, reachable: false)) == "Not in range. Recordings wait on the watch.", "out of range")
check(WatchRules.statusDetail(S(paired: true, installed: true, reachable: true, queueCount: 1, queueBytes: 0)) == "In range. 1 recording waiting.", "one waiting")
check(WatchRules.statusDetail(S(paired: true, installed: true, reachable: false, queueCount: 3, queueBytes: 2_097_152))
      == "Not in range. Recordings wait on the watch. 3 recordings waiting, 2.0 MB.", "three waiting")

// The participant card.
typealias P = WatchRules.Person
check(WatchRules.tally([]) == nil, "nobody on the card")
check(!WatchRules.everyoneAgreed([]), "an empty card never lets the watch start")
check(WatchRules.tally([P(name: "a", agreed: true), P(name: "b", agreed: false)])! == (1, 2), "tally")
check(!WatchRules.everyoneAgreed([P(name: "a", agreed: true), P(name: "b", agreed: false)]), "one missing")
check(WatchRules.everyoneAgreed([P(name: "a", agreed: true), P(name: "b", agreed: true)]), "all agreed")

// The note under "Upload from the watch" (Settings > Apple Watch) follows where write-ups happen.
check(WatchRules.uploadNote(uploadFromWatch: false, processOn: "device") == nil, "switch off: nothing to add")
check(WatchRules.uploadNote(uploadFromWatch: true, processOn: "cloud") == nil, "Cloud: the switch applies, no note")
check(WatchRules.uploadNote(uploadFromWatch: true, processOn: "device") == "Recordings go to this phone. Upload from the watch applies when write-ups are in Skjald Cloud.", "Device: says where recordings go")
check(WatchRules.uploadNote(uploadFromWatch: true, processOn: nil) != nil, "not read yet counts as the phone")
check(!WatchRules.footer.contains("Process on") && WatchRules.footer.contains("in Skjald Cloud when you choose it"), "footer names Skjald Cloud, not the old setting")

if failures == 0 { print("watch phone rules: all passed") } else { print("\(failures) failed"); exit(1) }
