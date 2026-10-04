// LOCAL MODIFICATION (not produced by `tauri ios init`): the Shortcuts actions Siri can run
// (design handoff v5.1, "System integration"): Start recording, Stop and write up,
// Send the last outcome, Ask. They only say what was asked (`SkjaldSystemAction`, gen/apple/Shared);
// the recording state lives in the webview, which acts on the event the plugin raises.
//
// iOS 16 has App Shortcuts; AppIntents is weak-linked, so every type is availability-guarded.

import AppIntents
import Foundation

@available(iOS 16.0, *)
struct StopAndWriteUpIntent: AppIntent {
  static var title: LocalizedStringResource = "Stop and write up"
  static var description = IntentDescription("Ends the recording and starts the write-up.")
  // The person lands on the write-up, which the webview opens after Stop.
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request("stop_requested")
    return .result()
  }
}

@available(iOS 16.0, *)
struct SendLastOutcomeIntent: AppIntent {
  static var title: LocalizedStringResource = "Send the last outcome"
  static var description = IntentDescription("Sends the latest outcome to the destination you chose.")
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request("send_last_requested")
    return .result()
  }
}

@available(iOS 16.0, *)
struct AskSkjaldIntent: AppIntent {
  static var title: LocalizedStringResource = "Ask"
  static var description = IntentDescription("Ask a question across all your meetings.")
  static var openAppWhenRun: Bool = true

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request("ask_requested")
    return .result()
  }
}

@available(iOS 16.0, *)
struct SkjaldShortcuts: AppShortcutsProvider {
  // Order matters: Spotlight and the icon's long-press show the first ones, so the two that
  // make sense with nothing running (Start recording, Ask) lead; Stop and Send follow.
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: StartRecordingControlIntent(),
      phrases: ["Start recording in \(.applicationName)", "Record a meeting with \(.applicationName)"],
      shortTitle: "Start recording",
      systemImageName: "waveform"
    )
    AppShortcut(
      intent: AskSkjaldIntent(),
      phrases: ["Ask \(.applicationName)", "Ask my meetings in \(.applicationName)"],
      shortTitle: "Ask",
      systemImageName: "text.bubble"
    )
    AppShortcut(
      intent: StopAndWriteUpIntent(),
      phrases: ["Stop and write up in \(.applicationName)", "Stop recording in \(.applicationName)"],
      shortTitle: "Stop and write up",
      systemImageName: "stop.circle"
    )
    AppShortcut(
      intent: SendLastOutcomeIntent(),
      phrases: ["Send the last outcome from \(.applicationName)", "Send my last outcome with \(.applicationName)"],
      shortTitle: "Send the last outcome",
      systemImageName: "paperplane"
    )
  }
}
