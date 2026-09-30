// Plain-Swift checks of the watch's pure rules (routing and the consent steps), run on the Mac:
//   frontend/scripts/test-watch-logic.sh
// There is no XCTest target for the watch app; these files have no watchOS dependency.

import Foundation

var failures = 0
func check(_ condition: @autoclosure () -> Bool, _ message: String, line: Int = #line) {
  if !condition() { failures += 1; print("FAIL (line \(line)): \(message)") }
}

@main
struct Main {
  static func main() {
    // Routing: phone nearby sends; cloud + upload toggle goes direct; otherwise queue.
    check(Routing.decide(phoneNearby: true, processOnCloud: false, uploadFromWatch: false) == .viaPhone, "nearby sends")
    check(Routing.decide(phoneNearby: true, processOnCloud: true, uploadFromWatch: true) == .viaPhone, "nearby wins over direct")
    check(Routing.decide(phoneNearby: false, processOnCloud: true, uploadFromWatch: true) == .directToCloud, "cloud + toggle goes direct")
    check(Routing.decide(phoneNearby: false, processOnCloud: true, uploadFromWatch: false) == .queue, "cloud without toggle queues")
    check(Routing.decide(phoneNearby: false, processOnCloud: false, uploadFromWatch: true) == .queue, "device mode queues, toggle or not")
    check(Routing.effective(.directToCloud) == .queue, "no cloud client yet: direct upload falls back to the queue")
    check(Routing.effective(.viaPhone) == .viaPhone, "via phone stays")
    check(Routing.sendingTitle(processOnCloud: true) == "Uploading", "cloud title")
    check(Routing.sendingTitle(processOnCloud: false) == "Sending to iPhone", "device title")

    // Consent: where everyone must agree the screen comes up whatever Announce says.
    check(ConsentRules(announce: false, strict: false).firstStep == .none, "announce off starts at once")
    check(!ConsentRules(announce: false, strict: false).gated, "announce off is not gated")
    check(ConsentRules(announce: true, strict: false).firstStep == .announce, "announce on says it")
    check(ConsentRules(announce: true, strict: true).firstStep == .strict, "strict asks the phone")
    check(ConsentRules(announce: false, strict: true).firstStep == .strict, "strict ignores the Announce switch")
    check(ConsentStep.announce.canStart, "said it can start")
    check(!ConsentStep.strict.canStart, "strict cannot start before asking")
    check(!ConsentStep.waiting(agreed: 0, total: 0).canStart, "nobody on the card is not agreement")
    check(!ConsentStep.waiting(agreed: 2, total: 3).canStart, "2 of 3 is not everyone")
    check(ConsentStep.waiting(agreed: 3, total: 3).canStart, "3 of 3 starts")
    check(ConsentStep.waiting(agreed: 0, total: 3).updated(agreed: 3, total: 3).canStart, "progress enables Start")
    check(ConsentStep.strict.updated(agreed: 3, total: 3) == .strict, "progress before asking is ignored")

    // Reminders follow "Show on Apple Watch"; other notifications always show.
    check(ReminderNotifications.shouldShow(category: "meeting-reminder-room", showReminders: true), "reminder shown")
    check(!ReminderNotifications.shouldShow(category: "meeting-reminder-room", showReminders: false), "reminder hidden")
    check(!ReminderNotifications.shouldShow(category: "meeting-reminder-call", showReminders: false), "call reminder hidden")
    check(ReminderNotifications.shouldShow(category: "outcome-ready", showReminders: false), "other notifications are not ours to hide")

    print(failures == 0 ? "watch logic: all checks passed" : "watch logic: \(failures) failed")
    exit(failures == 0 ? 0 : 1)
  }
}
