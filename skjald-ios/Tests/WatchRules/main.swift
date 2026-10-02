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
check(WatchRules.isValidChunk(index: 0, count: 1), "first of one")
check(!WatchRules.isValidChunk(index: 1, count: 1), "index past count")
check(!WatchRules.isValidChunk(index: -1, count: 3), "negative")
check(!WatchRules.isValidChunk(index: 0, count: 2001), "absurd count")
check(WatchRules.chunkFileName(index: 7, pathExtension: "") == "chunk-00007.m4a", "default extension")
check(WatchRules.chunkFileName(index: 12, pathExtension: "aac") == "chunk-00012.aac", "extension kept")
check(WatchRules.joinOrder(["chunk-00010.m4a", "x.txt", "chunk-00002.m4a"]) == ["chunk-00002.m4a", "chunk-00010.m4a"], "join order")
check(WatchRules.isComplete(chunkNames: ["chunk-00000.m4a", "chunk-00001.m4a"], expected: 2), "complete")
check(!WatchRules.isComplete(chunkNames: ["chunk-00000.m4a"], expected: 2), "incomplete")
check(!WatchRules.isComplete(chunkNames: [], expected: 0), "no metadata yet waits")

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

if failures == 0 { print("watch phone rules: all passed") } else { print("\(failures) failed"); exit(1) }
