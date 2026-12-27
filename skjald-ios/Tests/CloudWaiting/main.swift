import Foundation

// Checks the words and rules for a take waiting for Skjald Cloud (Sources/Features/CloudUpload/CloudWaitCopy.swift)
// and how Home's row shows it (Sources/Features/Home/Timeline.swift). Run with scripts/test-cloud-waiting.sh.

var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String, line: Int = #line) {
    if actual != expected { failures += 1; print("FAIL line \(line): \(what): got \(actual), expected \(expected)") }
}

// The core's words map to reasons; anything else still waits (as unknown).
expect(CloudWaitReason(word: "offline"), .offline, "offline")
expect(CloudWaitReason(word: "no_plan"), .noPlan, "no_plan")
expect(CloudWaitReason(word: "quota"), .quota, "quota")
expect(CloudWaitReason(word: "server"), .server, "server")
expect(CloudWaitReason(word: "sign_in"), .signIn, "sign_in")
expect(CloudWaitReason(word: "something new"), .unknown, "an unknown word")

// The decided copy, word for word.
expect(CloudWaitCopy.rowState(.offline), "Waiting for connection", "offline row")
expect(CloudWaitCopy.rowState(.noPlan), "Needs a Skjald Cloud plan", "no plan row")
expect(CloudWaitCopy.rowState(.quota), "Monthly hours used", "quota row")
expect(CloudWaitCopy.rowState(.server), "Skjald Cloud had a problem, trying again", "server row")
expect(CloudWaitCopy.downloadAction(size: "1.2 GB"), "Download models to write it up on the phone (1.2 GB)", "download action")
expect(CloudWaitCopy.downloadAction(size: nil), "Download models to write it up on the phone", "download action, size unknown")
expect(CloudWaitCopy.downloadAction(size: ""), "Download models to write it up on the phone", "download action, empty size")
expect(CloudWaitCopy.safe, "Your recording is safe on this phone.", "the safe line")

// Taps and tones.
for r in [CloudWaitReason.noPlan, .quota, .signIn] { expect(CloudWaitCopy.opensPlanSheet(r), true, "\(r) opens the plan sheet") }
for r in [CloudWaitReason.offline, .server, .unknown] { expect(CloudWaitCopy.opensPlanSheet(r), false, "\(r) does not") }
expect(CloudWaitCopy.needsAttention(.offline), false, "offline is calm")
expect(CloudWaitCopy.needsAttention(.noPlan), true, "no plan needs attention")

// Honesty: no page says Cloud wrote it, deleted anything, or that audio was (not) sent; every one says the recording is safe.
for r in [CloudWaitReason.offline, .noPlan, .quota, .server, .signIn, .unknown] {
    let p = CloudWaitCopy.page(r, device: "phone")
    expect(p.message.contains("Your recording is safe on this phone."), true, "\(r) says it is safe")
    expect(p.message.contains("Nothing is deleted."), true, "\(r) says nothing is deleted")
    let all = (p.eyebrow + p.title + p.message).lowercased()
    for banned in ["unfinished", "try again\"", "was sent", "not sent", "has been sent", "uploaded", "written up by skjald cloud", "failed"] {
        expect(all.contains(banned), false, "\(r) must not say \(banned)")
    }
}
expect(CloudWaitCopy.page(.noPlan, device: "iPad").message.contains("this iPad"), true, "the device word")
expect(CloudWaitCopy.page(.noPlan, device: "phone").planButton, "See plans", "plan button")
expect(CloudWaitCopy.page(.offline, device: "phone").planButton, nil, "no plan button offline")

// Cloud Unlimited past its fair-use line: no hours named, no bigger plan, no plan button; the recording is still safe.
let unl = CloudWaitCopy.page(.quota, device: "phone", unlimited: true)
expect(unl.planButton, nil, "unlimited: no plan button")
let unlAll = (unl.eyebrow + unl.title + unl.message).lowercased()
for banned in ["hour", "bigger plan", "plan", "limit", " used"] { expect(unlAll.contains(banned), false, "unlimited quota page must not say \(banned)") }
expect(unl.message.contains("Your recording is safe on this phone.") && unl.message.contains("Nothing is deleted."), true, "unlimited quota page is honest and safe")
expect(CloudWaitCopy.page(.quota, device: "phone", unlimited: false).planButton, "See plans", "the other plans keep See plans")
expect(CloudWaitCopy.page(.noPlan, device: "phone", unlimited: true).planButton, "See plans", "unlimited changes only the quota page")

// The network: only a move to online retries.
expect(CloudWaitCopy.networkRecovered(wasOnline: nil, isOnline: true), true, "first look, online")
expect(CloudWaitCopy.networkRecovered(wasOnline: false, isOnline: true), true, "back online")
expect(CloudWaitCopy.networkRecovered(wasOnline: true, isOnline: true), false, "still online")
expect(CloudWaitCopy.networkRecovered(wasOnline: true, isOnline: false), false, "went offline")

// Home's row.
let base = TimelineEntry(id: "m", title: "T", startedAt: Date(), status: nil, duration: 1860, state: nil, waitingReason: "no_plan")
let row = SessionRowMeta(base)
expect(row.parts.map(\.text), ["31 MIN", "NEEDS A SKJALD CLOUD PLAN"], "a waiting row")
expect(row.parts.last?.tone, .pink, "no plan is pink")
expect(row.waits, true, "a waiting row may wrap")
expect(SessionRowMeta(TimelineEntry(id: "m", title: "T", startedAt: Date(), status: nil, state: nil, waitingReason: "offline")).parts.last?.tone, .dim, "offline is dim")
var writing = base; writing.state = "writing"
expect(SessionRowMeta(writing).parts.last?.text, "WRITING", "writing wins over waiting")
expect(SessionRowMeta(writing).waits, false, "a writing row does not wrap")
var ready = base; ready.state = "ready"
expect(SessionRowMeta(ready).parts.last?.text, "WRITE-UP READY", "a written outcome wins")
var plain = base; plain.waitingReason = nil
expect(SessionRowMeta(plain).parts.map(\.text), ["31 MIN"], "no waiting, no state: unchanged")
expect(SessionRowMeta(base).spoken(title: "T", when: "09:30").contains("needs a skjald cloud plan"), true, "spoken")

if failures == 0 { print("cloud waiting: all checks passed") } else { print("\(failures) failed"); exit(1) }
