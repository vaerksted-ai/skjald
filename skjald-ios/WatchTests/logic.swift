// Plain-Swift checks of the watch's pure rules (routing, the consent steps, the interruption policy and
// the recording screen's controls), run on the Mac:
//   skjald-ios/scripts/test-watch-logic.sh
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
    check(Routing.effective(.directToCloud) == .queue, "the watch cannot upload by itself yet: direct upload falls back to the queue")
    check(Routing.effective(.viaPhone) == .viaPhone, "via phone stays")
    check(Routing.sendingTitle(processOnCloud: true) == "Uploading", "cloud title")
    check(Routing.sendingTitle(processOnCloud: false) == "Sending to iPhone", "device title")

    // Where it is written up, from the phone's context value; unknown never claims Cloud.
    check(ProcessOn(context: "device") == .device, "device")
    check(ProcessOn(context: "cloud") == .cloud, "cloud")
    check(ProcessOn(context: "ask") == .ask, "per meeting on the phone")
    check(ProcessOn(context: "later") == .device, "an unknown value reads as the phone")
    check(ProcessOn(context: nil) == .device, "no value reads as the phone")
    // "Sent" copy follows it (T-27); per meeting, the watch names only the phone.
    check(Routing.deliveredCopy(processOn: .device) == .init(title: "Sent to iPhone", body: "It is being written up on your phone."), "sent, device")
    check(Routing.deliveredCopy(processOn: .cloud) == .init(title: "Sent", body: "Being written up in Skjald Cloud."), "sent, cloud")
    check(Routing.deliveredCopy(processOn: .ask) == .init(title: "Sent to iPhone", body: "Your phone writes it up."), "sent, decided per meeting")

    check(Routing.deliveredClearSeconds == 5, "the sent screen clears itself after 5 seconds")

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

    // Interruptions: resume if the microphone is back; with the wrist down wait for the person;
    // with the app in front there is nothing to wait for.
    check(InterruptionPolicy.afterEnd(resumed: true, appIsActive: false) == .continueRecording, "resumed in the background carries on")
    check(InterruptionPolicy.afterEnd(resumed: true, appIsActive: true) == .continueRecording, "resumed in front carries on")
    check(InterruptionPolicy.afterEnd(resumed: false, appIsActive: false) == .waitForUser, "cannot resume in the background: wait")
    check(InterruptionPolicy.afterEnd(resumed: false, appIsActive: true) == .stopAndKeep, "cannot resume in front: keep what exists")
    check(!InterruptionPolicy.shouldNotifyForSilence(secondsSinceBegan: 44, appIsActive: false), "no notice before the limit")
    check(InterruptionPolicy.shouldNotifyForSilence(secondsSinceBegan: 45, appIsActive: false), "notice at the limit")
    check(!InterruptionPolicy.shouldNotifyForSilence(secondsSinceBegan: 600, appIsActive: true), "no notice with the app in front")
    check(!InterruptionPolicy.shouldGiveUp(waitedSeconds: 599), "waits up to ten minutes")
    check(InterruptionPolicy.shouldGiveUp(waitedSeconds: 600), "saves it as it is after ten minutes")

    // Stop is a press and hold (T-26): the pill fills over 0.6 s, a tap earns the hint.
    check(HoldToStop.seconds == 0.6, "hold is 0.6 s")
    check(HoldToStop.fill(heldFor: 0) == 0, "empty at touch down")
    check(HoldToStop.fill(heldFor: 0.3) == 0.5, "half way at 0.3 s")
    check(HoldToStop.fill(heldFor: 0.6) == 1, "full at 0.6 s")
    check(HoldToStop.fill(heldFor: 2) == 1, "never past full")
    check(HoldToStop.fill(heldFor: -1) == 0, "never below empty")
    check(!HoldToStop.stops(heldFor: 0.59), "not yet")
    check(HoldToStop.stops(heldFor: 0.6), "stops at the limit")
    check(HoldToStop.release(heldFor: 0.1) == .hint, "a tap shows Hold to stop")
    check(HoldToStop.release(heldFor: 0.6) == .stop, "a finished hold stops")
    check(HoldToStop.hintSeconds > 0, "the hint shows for a moment")

    // Pause is the person's own state, apart from the interruption wait.
    check(PauseRules.canPause(isRecording: true, paused: false, waitingToResume: false), "pause while recording")
    check(!PauseRules.canPause(isRecording: true, paused: true, waitingToResume: false), "not twice")
    check(!PauseRules.canPause(isRecording: true, paused: false, waitingToResume: true), "not while waiting for the microphone")
    check(!PauseRules.canPause(isRecording: false, paused: false, waitingToResume: false), "nothing to pause")
    check(PauseRules.canResume(isRecording: true, paused: true), "resume a pause")
    check(!PauseRules.canResume(isRecording: true, paused: false), "nothing to resume")
    check(!PauseRules.canResume(isRecording: false, paused: true), "a stopped recording does not resume")
    check(PauseRules.resumesOnActivate(paused: false, waitingToResume: true), "coming to the front resumes an interruption wait")
    check(!PauseRules.resumesOnActivate(paused: true, waitingToResume: false), "coming to the front leaves a pause alone")
    check(!PauseRules.resumesOnActivate(paused: false, waitingToResume: false), "nothing to resume on activate")
    check(PauseRules.resumesOnInterruptionEnd(paused: false), "an interruption ending takes the microphone back")
    check(!PauseRules.resumesOnInterruptionEnd(paused: true), "an interruption ending does not end a pause")
    check(PauseRules.canMark(isRecording: true, paused: false), "mark while recording")
    check(!PauseRules.canMark(isRecording: true, paused: true), "no mark while paused")

    // The length limit is on recorded time: three hours of audio, however long the pauses.
    check(RecordingLimit.recordedSeconds == 3 * 60 * 60, "three hours")
    check(!RecordingLimit.reached(recordedSeconds: 3 * 60 * 60 - 1), "under the limit")
    check(RecordingLimit.reached(recordedSeconds: 3 * 60 * 60), "at the limit")

    // A recording that ended early says so, with the length that was saved.
    check(EarlyEndNotice.line(seconds: 41 * 60 + 8, in: .english) == "Ended early at 41:08. Saved.", "recovered recording, 41:08")
    check(EarlyEndNotice.line(seconds: 20, in: .english) == "Ended early at 00:20. Saved.", "under a minute keeps the clock")
    check(EarlyEndNotice.line(seconds: 3 * 60 * 60, in: .english) == "Ended early at 180:00. Saved.", "a long recording stays in minutes")
    check(EarlyEndNotice.saved(seconds: 600, in: .english) == "10 min saved", "the give-up notification body")
    check(EarlyEndNotice.saved(seconds: 20, in: .english) == "Under 1 min saved", "the give-up notification body under a minute")
    check(EarlyEndNotice.title(in: .english) == "Recording ended early", "the give-up notification title")
    EarlyEndNotice.remember(seconds: 120)
    check(UserDefaults.standard.string(forKey: EarlyEndNotice.key) == EarlyEndNotice.line(seconds: 120), "remembered for the next open")
    EarlyEndNotice.clear()
    check(UserDefaults.standard.string(forKey: EarlyEndNotice.key) == nil, "cleared once dismissed")

    // The one note under Record: failure, early end, queued, ready, writing up, in that order.
    let now = Date()
    let recent = now.addingTimeInterval(-60)
    let stale = now.addingTimeInterval(-(StartNote.writingUpMinutes * 60 + 1))
    func pick(failure: String? = nil, early: String = "", queued: Bool = false, ready: Bool = false, writing: Date? = nil) -> StartNote? {
      StartNote.pick(failure: failure, endedEarly: early, queued: queued, ready: ready, writingUpSince: writing, now: now)
    }
    check(pick() == nil, "no note when there is nothing to say")
    check(pick(failure: "No mic", early: "Ended", queued: true, ready: true, writing: recent) == .failure("No mic"), "a failure comes first")
    check(pick(failure: "", early: "Ended", queued: true, ready: true, writing: recent) == .endedEarly("Ended"), "an empty failure is no failure")
    check(pick(early: "Ended", queued: true, ready: true, writing: recent) == .endedEarly("Ended"), "an early end comes before the phone states")
    check(pick(queued: true, ready: true, writing: recent) == .queued, "queued comes before ready")
    check(pick(ready: true, writing: recent) == .ready, "ready comes before writing up")
    check(pick(writing: recent) == .writingUp, "writing up shows after the phone took it")
    check(pick(writing: stale) == nil, "writing up gives up after a while")
    check(Routing.writingUpText(processOn: .device) == "Writing up on iPhone", "writing up on the phone")
    check(Routing.writingUpText(processOn: .ask) == "Writing up on iPhone", "per-meeting choice names only the phone")
    check(Routing.writingUpText(processOn: .cloud) == "Writing up in Skjald Cloud", "writing up in the cloud")

    // Danish on the wrist: the first Danish or English language of the watch picks the words.
    check(WatchLanguage.pick(from: ["da-DK"]) == .danish, "Danish watch")
    check(WatchLanguage.pick(from: ["da"]) == .danish, "bare Danish")
    check(WatchLanguage.pick(from: ["en-US", "da-DK"]) == .english, "the first language wins")
    check(WatchLanguage.pick(from: ["de-DE", "da-DK"]) == .danish, "unsupported languages are skipped")
    check(WatchLanguage.pick(from: ["sv-SE"]) == .english, "Swedish is not on the wrist yet")
    check(WatchLanguage.pick(from: []) == .english, "no language reads as English")
    check(WatchCopy.t("Record", in: .english) == "Record", "English is the key")
    check(WatchCopy.t("Record", in: .danish) == "Optag", "Danish Record")
    check(WatchCopy.t("No such line", in: .danish) == "No such line", "a missing line shows in English")
    // The words that reach the wrist through the rules (routing, notices) all have a Danish line.
    for cloud in [true, false] {
      let title = Routing.sendingTitle(processOnCloud: cloud)
      check(WatchCopy.t(title, in: .danish) != title, "Danish sending title: \(title)")
    }
    for on in [ProcessOn.device, .cloud, .ask] {
      let copy = Routing.deliveredCopy(processOn: on)
      check(WatchCopy.t(copy.title, in: .danish) != copy.title, "Danish sent title: \(copy.title)")
      check(WatchCopy.t(copy.body, in: .danish) != copy.body, "Danish sent body: \(copy.body)")
    }
    check(EarlyEndNotice.line(seconds: 41 * 60 + 8, in: .danish) == "Stoppede efter 41:08. Gemt.", "Danish early end, 41:08")
    check(EarlyEndNotice.saved(seconds: 42 * 60, in: .danish) == "42 min gemt", "Danish give-up notification body")
    check(EarlyEndNotice.saved(seconds: 20, in: .danish) == "Under 1 min gemt", "Danish give-up notification body under a minute")
    for on in [ProcessOn.device, .cloud] {
      let text = Routing.writingUpText(processOn: on)
      check(WatchCopy.t(text, in: .danish) != text, "Danish writing up: \(text)")
    }
    check(WatchCopy.agreed(2, of: 3, in: .english) == "2 of 3 agreed", "English agreed")
    check(WatchCopy.agreed(2, of: 3, in: .danish) == "2 af 3 har sagt ja", "Danish agreed")
    check(WatchCopy.spokenTime(minutes: 1, seconds: 2, in: .danish) == "1 minut 2 sekunder", "Danish spoken time")
    check(WatchCopy.spokenTime(minutes: 2, seconds: 1, in: .english) == "2 minutes 1 second", "English spoken time")
    for (english, danish) in WatchCopy.danish { check(!danish.isEmpty && (danish != english || english == "REC"), "Danish line for: \(english)") }

    print(failures == 0 ? "watch logic: all checks passed" : "watch logic: \(failures) failed")
    exit(failures == 0 ? 0 : 1)
  }
}
