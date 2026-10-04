// LOCAL MODIFICATION (not produced by `tauri ios init`): owns the recording Live
// Activity on the app side. Created by name from tauri-plugin-recording-session
// (NSClassFromString), which relays start/update/end as notifications - see that
// plugin's SkjaldLiveActivityNotification for why ActivityKit lives here.

import ActivityKit
import Foundation

@objc(SkjaldLiveActivityController)
final class SkjaldLiveActivityController: NSObject {
  /// `Activity<SkjaldRecordingAttributes>`, type-erased so this class can be
  /// declared on iOS versions without ActivityKit.
  private var activity: Any?
  /// Last state sent, and the one-second tick that advances its waveform `phase`.
  private var lastState: Any?
  private var ticker: Timer?

  override init() {
    super.init()
    NotificationCenter.default.addObserver(
      self,
      selector: #selector(handleCommand(_:)),
      name: Notification.Name("skjald.liveActivity.command"),
      object: nil
    )
  }

  deinit {
    NotificationCenter.default.removeObserver(self)
  }

  @objc private func handleCommand(_ notification: Notification) {
    // Buttons in a Live Activity need iOS 17; without Stop it is not worth showing.
    guard #available(iOS 17.0, *), let info = notification.userInfo, let action = info["action"] as? String else {
      return
    }
    switch action {
    case "start":
      let startedAtMs = info["startedAtMs"] as? Double ?? Date().timeIntervalSince1970 * 1000
      start(title: info["title"] as? String ?? "", timerStart: Date(timeIntervalSince1970: startedAtMs / 1000))
    case "update":
      let startedAtMs = info["startedAtMs"] as? Double ?? Date().timeIntervalSince1970 * 1000
      update(
        SkjaldRecordingAttributes.ContentState(
          paused: info["paused"] as? Bool ?? false,
          timerStart: Date(timeIntervalSince1970: startedAtMs / 1000),
          elapsedSeconds: info["elapsedSeconds"] as? Double ?? 0
        )
      )
    case "end":
      end()
    default:
      break
    }
  }

  @available(iOS 17.0, *)
  private func start(title: String, timerStart: Date) {
    guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
    end()
    let state = SkjaldRecordingAttributes.ContentState(paused: false, timerStart: timerStart, elapsedSeconds: 0)
    do {
      lastState = state
      activity = try Activity.request(
        attributes: SkjaldRecordingAttributes(title: title),
        content: ActivityContent(state: state, staleDate: nil),
        pushType: nil
      )
      startTicker(paused: false)
    } catch {
      NSLog("[SkjaldLiveActivity] could not start: \(error)")
    }
  }

  @available(iOS 17.0, *)
  private func update(_ state: SkjaldRecordingAttributes.ContentState) {
    guard let activity = activity as? Activity<SkjaldRecordingAttributes> else { return }
    var state = state
    if let last = lastState as? SkjaldRecordingAttributes.ContentState { state.phase = last.phase }
    lastState = state
    Task { await activity.update(ActivityContent(state: state, staleDate: nil)) }
    startTicker(paused: state.paused)
  }

  /// The waveform moves because the app says so once a second; stopped while paused or ended.
  @available(iOS 17.0, *)
  private func startTicker(paused: Bool) {
    ticker?.invalidate()
    ticker = nil
    guard !paused else { return }
    ticker = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
      guard let self, var state = self.lastState as? SkjaldRecordingAttributes.ContentState,
        let activity = self.activity as? Activity<SkjaldRecordingAttributes>
      else { return }
      state.phase += 1
      self.lastState = state
      Task { await activity.update(ActivityContent(state: state, staleDate: nil)) }
    }
  }

  private func end() {
    guard #available(iOS 17.0, *) else { return }
    // Also ends any activity left over from a previous launch.
    for leftover in Activity<SkjaldRecordingAttributes>.activities {
      Task { await leftover.end(nil, dismissalPolicy: .immediate) }
    }
    activity = nil
    lastState = nil
    ticker?.invalidate()
    ticker = nil
  }
}
