import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let now = Date(timeIntervalSince1970: 1_800_000_000)
func snap(_ f: (inout SyncSnapshot) -> Void = { _ in }) -> SyncSnapshot { var s = SyncSnapshot(); s.enabled = true; f(&s); return s }

// MARK: Lines
check(SyncCopy.devicesLine(devices: 2, lastSynced: now.addingTimeInterval(-300), now: now) == "On 2 devices · last synced 5 min ago", "devices and time")
check(SyncCopy.devicesLine(devices: 1, lastSynced: now.addingTimeInterval(-10), now: now) == "On 1 device · last synced just now", "one device, just now")
check(SyncCopy.devicesLine(devices: 3, lastSynced: nil, now: now) == "On 3 devices · not synced yet", "never synced")
check(SyncCopy.devicesLine(devices: 0, lastSynced: nil, now: now) == "Not synced yet", "unknown devices")
check(SyncCopy.ago(now.addingTimeInterval(-3 * 3600), now: now) == "3 h ago", "hours")
check(SyncCopy.ago(now.addingTimeInterval(-30 * 3600), now: now) == "yesterday", "yesterday")
check(SyncCopy.hours(86.3) == "86" && SyncCopy.hours(3.46) == "3.5" && SyncCopy.hours(0) == "0" && SyncCopy.hours(2.0) == "2" && SyncCopy.hours(-1) == "0", "hours format")
check(SyncCopy.hoursLine(used: 86.3, cap: 200) == "86 of 200 hours", "hours used of cap")
check(SyncCopy.hoursLine(used: 12, cap: nil) == "12 hours" && SyncCopy.hoursLine(used: 1, cap: nil) == "1 hour", "unknown cap")
check(SyncCopy.hoursSpoken(used: 86.3, cap: 200) == "86 of 200 hours of synced meetings used", "VoiceOver for the bar")
check(SyncCopy.hoursFraction(used: 100, cap: 200) == 0.5 && SyncCopy.hoursFraction(used: 300, cap: 200) == 1 && SyncCopy.hoursFraction(used: 3, cap: nil) == 0, "bar fraction is clamped")
check(SyncCopy.overLine(over: 12, cap: 200, held: 4) == "12 hours over your 200. 4 meetings wait here and nothing was removed.", "hours over")
check(SyncCopy.overLine(over: 1, cap: 50, held: 1) == "1 hour over your 50. 1 meeting waits here and nothing was removed.", "hours over, singular")
check(SyncCopy.overLine(over: 0, cap: 200, held: 0) == nil, "nothing over, nothing said")

// MARK: Notices
check(SyncCopy.notice(SyncSnapshot(), signedIn: true) == nil, "sync off says nothing")
check(SyncCopy.notice(snap(), signedIn: true) == nil, "healthy says nothing")
check(SyncCopy.notice(snap(), signedIn: false)?.action == .signIn, "signed out: sign in")
check(SyncCopy.notice(snap { $0.paused = "signed_out" }, signedIn: true)?.action == .signIn, "paused signed out: sign in")
check(SyncCopy.notice(snap { $0.paused = "frozen" }, signedIn: true)?.action == .plans, "plan lapse: plans")
check(SyncCopy.notice(snap { $0.paused = "frozen" }, signedIn: true)!.text.contains("Nothing was removed"), "lapse says nothing was removed")
check(SyncCopy.notice(snap { $0.paused = "revoked" }, signedIn: true)?.action == .turnOff, "revoked: turn off here")
check(SyncCopy.notice(snap { $0.paused = "needs_key" }, signedIn: true)?.action == .recoveryCode, "needs key: recovery code")
var erased = SyncSnapshot(); erased.paused = "erased"
check(SyncCopy.notice(erased, signedIn: true)?.action == .turnOn, "erased shows even though sync switched itself off")
check(SyncCopy.notice(snap { $0.errorCode = "quota_bytes" }, signedIn: true)?.action == .plans, "full storage: plans")
check(SyncCopy.notice(snap { $0.errorCode = "device_limit" }, signedIn: true)?.action == .devices, "device limit: devices")
check(SyncCopy.notice(snap { $0.errorCode = "upgrade_required" }, signedIn: true)?.action == .update, "update")
check(SyncCopy.notice(snap { $0.hoursOver = 12; $0.hoursCap = 200; $0.heldBack = 3 }, signedIn: true)?.action == .plans, "hours over: plans")
check(SyncCopy.notice(snap { $0.needsKeyRecords = 2 }, signedIn: true)?.action == .recoveryCode, "records that need the key")
check(SyncCopy.notice(snap { $0.newerVersionRecords = 1 }, signedIn: true)?.action == .update, "newer records")
check(SyncCopy.notice(snap { $0.failed = 2 }, signedIn: true)?.transient == true, "failed changes retry quietly")
check(SyncCopy.notice(snap { $0.errorCode = "network" }, signedIn: true)?.transient == true, "network is transient")
check(SyncCopy.notice(snap { $0.paused = "frozen"; $0.errorCode = "network" }, signedIn: true)?.action == .plans, "a pause outranks a passing error")
check(SyncCopy.notice(snap { $0.paused = "revoked" }, signedIn: false)?.action == .signIn, "signed out outranks the rest")
let allNotices = ["frozen", "revoked", "needs_key", "signed_out", "erased"].compactMap { p -> SyncNotice? in
    var s = snap { $0.paused = p }; if p == "erased" { s.enabled = false }; return SyncCopy.notice(s, signedIn: true) }
check(allNotices.count == 5 && allNotices.allSatisfy { !$0.text.contains("!") && !$0.short.contains("!") && $0.short.count <= 48 }, "notices: no exclamation marks, short lines stay short")
check(allNotices.allSatisfy { $0.text.lowercased().contains("kept") || $0.text.lowercased().contains("removed") || $0.text.lowercased().contains("stay") }, "every pause says what still works")

// Home's header: a hiccup is not news until it lasts
check(SyncCopy.homeLine(snap { $0.errorCode = "network"; $0.lastSyncedAt = now.addingTimeInterval(-600) }, signedIn: true, now: now) == nil, "a recent hiccup stays out of Home")
check(SyncCopy.homeLine(snap { $0.errorCode = "network"; $0.lastSyncedAt = now.addingTimeInterval(-90_000) }, signedIn: true, now: now) == "Sync is waiting to retry", "a day-old hiccup shows")
check(SyncCopy.homeLine(snap { $0.errorCode = "network" }, signedIn: true, now: now) != nil, "never synced and failing shows")
check(SyncCopy.homeLine(snap { $0.paused = "frozen" }, signedIn: true, now: now) == "Sync paused: your plan has ended", "a pause shows at once")
check(SyncCopy.homeLine(snap(), signedIn: true, now: now) == nil && SyncCopy.homeLine(SyncSnapshot(), signedIn: true, now: now) == nil, "healthy or off: no line")

// MARK: Failures
check(SyncCopy.failure(code: "wrong_recovery_code", message: "x").contains("does not open"), "wrong code")
check(SyncCopy.failure(code: "bad_recovery_code", message: "x").contains("not a recovery code"), "bad code")
check(SyncCopy.failure(code: "who_knows", message: "Odd.") == "Odd." && SyncCopy.failure(code: "who_knows", message: "").contains("Try again"), "unknown codes keep the core's sentence")
check(SyncCopy.offersPlans(code: "no_plan") && SyncCopy.offersPlans(code: "sync_frozen") && !SyncCopy.offersPlans(code: "network"), "which failures offer the plan sheet")

check(SyncCopy.deleteCopyPhraseMatches(" Delete Synced Copy ") && !SyncCopy.deleteCopyPhraseMatches("delete everything") && !SyncCopy.deleteCopyPhraseMatches(""), "the typed phrase for deleting the synced copy")

// MARK: FROM and SYNCED
let mac = SyncDeviceInfo(id: "d1", name: "Mac", platform: "macos")
let longMac = SyncDeviceInfo(id: "d2", name: "Sebastian's MacBook Pro 16-inch", platform: "macos")
let ipad = SyncDeviceInfo(id: "d3", name: "", platform: "ipados")
let devs = ["d1": mac, "d2": longMac, "d3": ipad]
check(SyncCopy.fromDevice(originId: nil, devices: devs) == nil, "made here: no tag")
check(SyncCopy.fromDevice(originId: "", devices: devs) == nil, "empty origin: no tag")
check(SyncCopy.fromDevice(originId: "d1", devices: devs)?.text == "FROM MAC", "short name")
check(SyncCopy.fromDevice(originId: "d2", devices: devs)?.text == "FROM MAC", "a long name falls back to the platform")
check(SyncCopy.fromDevice(originId: "d2", devices: devs)?.spoken == "from Sebastian's MacBook Pro 16-inch", "but VoiceOver keeps the name")
check(SyncCopy.fromDevice(originId: "d3", devices: devs)?.text == "FROM IPAD", "no name: the platform")
check(SyncCopy.fromDevice(originId: "gone", devices: devs)?.text == "FROM ANOTHER DEVICE", "a device no longer listed")
check(SyncCopy.fromDevice(originId: "d1", devices: [:])?.text == "FROM ANOTHER DEVICE", "names not fetched yet")
check(SyncCopy.sessionTag(synced: true)?.text == "SYNCED" && SyncCopy.sessionTag(synced: false) == nil, "SYNCED only when acknowledged")

// MARK: History
check(SyncHistory.allCases.map(\.rawValue) == ["new", "30d", "all"], "history words match the core")
check(SyncHistory.wider(than: "new") == [.last30, .all] && SyncHistory.wider(than: "30d") == [.all] && SyncHistory.wider(than: "all").isEmpty, "only wider choices are offered later")
check(SyncHistory.wider(than: nil).count == 2, "unknown current: wider than new")
check(SyncHistory.detail(meetings: 84, hours: 12.4, choice: .last30) == "84 meetings, about 12 hours.", "history preview")
check(SyncHistory.detail(meetings: 1, hours: 1, choice: .all) == "1 meeting, about 1 hour.", "history preview singular")
check(SyncHistory.detail(meetings: 0, hours: 0, choice: .all) == "No past meetings to add.", "nothing to add")
check(SyncHistory.detail(meetings: 9, hours: 3, choice: .new) == "Meetings you record from now on.", "new only adds nothing old")

// MARK: Setup flow
var setup = SyncSetup()
check(setup.step == .explain && setup.history == .last30 && setup.wifiOnly, "defaults: last 30 days, Wi-Fi only for history")
setup.goToHistory(); check(setup.step == .history, "explain to history")
setup.back(); check(setup.step == .explain, "back")
setup.goToHistory(); setup.enableStarted(); check(setup.step == .working && !setup.canDismissByGesture, "working cannot be pulled away")
setup.enableFinished(needsRecoveryCode: false, newRecoveryCode: true)
check(setup.step == .showCode && !setup.canDismissByGesture, "the first device shows the code and cannot be dismissed by accident")
check(!setup.canFinishCode(code: "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ"), "not saved until the first group is typed")
setup.typedGroup = "208h"
check(setup.canFinishCode(code: "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ"), "the first group typed back, any case")
setup.typedGroup = "2O8H"
check(setup.canFinishCode(code: "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ"), "O reads as zero, as in the code")
setup.typedGroup = "208"
check(!setup.canFinishCode(code: "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ"), "three characters are not a group")
setup.codeSaved(); check(setup.step == .finished && setup.typedGroup.isEmpty && setup.canDismissByGesture, "saved: finished, field cleared")
var second = SyncSetup()
second.enableStarted(); second.enableFinished(needsRecoveryCode: true, newRecoveryCode: false)
check(second.step == .enterCode && second.secondDevice, "a second device without a key asks for the code")
second.enableStarted(); second.enableFailed(code: "wrong_recovery_code", message: "")
check(second.step == .enterCode && second.failure?.contains("does not open") == true, "a wrong code stays on the code screen with the reason")
second.enableStarted(); second.enableFinished(needsRecoveryCode: false, newRecoveryCode: false)
check(second.step == .finished && second.failure == nil, "a second device with the right code is done, no code shown")
var failing = SyncSetup(); failing.goToHistory(); failing.enableStarted(); failing.enableFailed(code: "no_plan", message: "")
check(failing.step == .history && failing.failureOffersPlans, "a failure returns to the choice and offers plans when that is the cure")
var keyEnabled = SyncSetup(); keyEnabled.enableStarted(); keyEnabled.enableFinished(needsRecoveryCode: false, newRecoveryCode: false)
check(keyEnabled.step == .finished, "second device with iCloud Keychain key: no code at all")

// MARK: Recovery code feedback (the core's known-answer code: bytes 10 11 ... 1f)
let kat = "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ"
check(RecoveryCodeInput.feedback(kat) == .valid, "the core's code is valid")
check(RecoveryCodeInput.feedback(kat.lowercased()) == .valid, "lower case")
check(RecoveryCodeInput.feedback(kat.replacingOccurrences(of: "-", with: " ")) == .valid, "spaces for hyphens")
check(RecoveryCodeInput.feedback("208H44RM2MB1E60S38DHR78Y3WMVHMQQ") == .valid, "no separators")
check(RecoveryCodeInput.feedback(kat.replacingOccurrences(of: "0", with: "O")) == .valid, "O read as 0")
check(RecoveryCodeInput.feedback("") == .empty && RecoveryCodeInput.feedback(" - ") == .empty, "nothing typed")
check(RecoveryCodeInput.feedback("208H-44RM") == .incomplete(have: 8), "still typing")
check(RecoveryCodeInput.feedback(kat + "A") == .tooLong, "too long")
check(RecoveryCodeInput.feedback("208U-44RM") == .badCharacter(position: 4), "U is not in the alphabet")
check(RecoveryCodeInput.feedback("20 8U") == .badCharacter(position: 4), "positions count characters, not separators")
// every single-character substitution is caught, as the core promises
var caught = 0, total = 0
let chars = Array(RecoveryCodeInput.normalized(kat))
for i in 0..<chars.count {
    for a in RecoveryCodeInput.alphabet where a != chars[i] {
        var c = chars; c[i] = a; total += 1
        if RecoveryCodeInput.feedback(String(c)) == .checksum { caught += 1 }
    }
}
check(caught == total && total == 32 * 31, "all \(total) single-character typos are named (\(caught))")
check(RecoveryCodeInput.feedback(String(chars.reversed())) != .valid, "a reversed code is not valid")
check(RecoveryCodeInput.grouped("208h44rm2") == "208H-44RM-2", "grouping while typing")
check(RecoveryCodeInput.firstGroup(of: kat) == "208H", "first group")
check(RecoveryCodeInput.message(.valid)?.good == true && RecoveryCodeInput.message(.checksum)?.good == false && RecoveryCodeInput.message(.empty) == nil, "messages")
check(RecoveryCodeInput.message(.incomplete(have: 8))?.text == "8 of 32 characters", "progress message")

// MARK: Schedule
let on = SyncSchedule.Gate(flagOn: true, enabled: true, paused: nil, recording: false)
func decide(_ t: SyncTrigger, _ gate: SyncSchedule.Gate = on, lastRun: Date? = nil, lastFailure: Date? = nil, failures: Int = 0) -> SyncSchedule.Decision {
    SyncSchedule.decide(t, gate: gate, now: now, lastRun: lastRun, lastFailure: lastFailure, failures: failures)
}
var off = on; off.flagOn = false
var notEnabled = on; notEnabled.enabled = false
check(decide(.launch, off) == .skip && decide(.manual, off) == .skip && decide(.background, off) == .skip, "flag off: nothing ever runs")
check(decide(.launch, notEnabled) == .skip && decide(.foreground, notEnabled) == .skip && decide(.manual, notEnabled) == .skip, "sync off: nothing runs")
check(decide(.launch) == .run && decide(.edit) == .run && decide(.background) == .run && decide(.recordingSaved) == .run, "enabled: runs")
var recording = on; recording.recording = true
check(decide(.launch, recording) == .wait(15) && decide(.edit, recording) == .wait(15) && decide(.background, recording) == .wait(15) && decide(.manual, recording) == .wait(15), "never during a recording: wait")
for p in ["revoked", "erased", "needs_key", "signed_out"] {
    var g = on; g.paused = p
    check(decide(.launch, g) == .skip && decide(.foreground, g) == .skip && decide(.edit, g) == .skip && decide(.background, g) == .skip, "\(p): no automatic pass")
    check(decide(.manual, g) == .run, "\(p): a manual pass may try")
}
var frozen = on; frozen.paused = "frozen"
check(decide(.launch, frozen) == .run && decide(.foreground, frozen) == .run && decide(.background, frozen) == .run, "lapse: pulling continues")
check(decide(.edit, frozen) == .skip && decide(.recordingSaved, frozen) == .skip, "lapse: no pushing after edits")
check(SyncSchedule.debounce(.edit) == 5 && SyncSchedule.debounce(.recordingSaved) == 10 && SyncSchedule.debounce(.launch) == 0, "debounce")
check(SyncSchedule.backoff(failures: 0) == 0 && SyncSchedule.backoff(failures: 1) == 30 && SyncSchedule.backoff(failures: 2) == 60 && SyncSchedule.backoff(failures: 4) == 240, "backoff doubles")
check(SyncSchedule.backoff(failures: 6) == 900 && SyncSchedule.backoff(failures: 50) == 900, "backoff stops at 15 minutes")
check(decide(.foreground, lastFailure: now.addingTimeInterval(-10), failures: 1) == .wait(20), "after a failure, wait out the backoff")
check(decide(.launch, lastFailure: now.addingTimeInterval(-40), failures: 1) == .run, "backoff over")
check(decide(.manual, lastFailure: now.addingTimeInterval(-1), failures: 5) == .run, "a person's tap ignores the backoff")
check(decide(.foreground, lastRun: now.addingTimeInterval(-20)) == .wait(40), "foreground does not thrash")
check(decide(.launch, lastRun: now.addingTimeInterval(-20)) == .run, "launch is not throttled")
check(SyncSchedule.isFailure(errorCode: "network") && !SyncSchedule.isFailure(errorCode: nil) && !SyncSchedule.isFailure(errorCode: "sign_in_required"), "what counts as a failure")
check(SyncSchedule.backgroundBudget <= 25, "the background pass stays inside the system's budget")

if failures == 0 { print("sync rules: all checks passed") } else { print("\(failures) failed"); exit(1) }
