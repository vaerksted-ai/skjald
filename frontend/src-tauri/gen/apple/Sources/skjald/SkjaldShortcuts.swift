// LOCAL MODIFICATION (not produced by `tauri ios init`): the Shortcuts actions Siri can run
// (design handoff v5.1, "System integration"): Start recording, Stop and write up, Add a mark,
// Send the last outcome. They only say what was asked (`SkjaldSystemAction`, gen/apple/Shared);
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
struct AddMarkIntent: AppIntent {
  static var title: LocalizedStringResource = "Add a mark"
  static var description = IntentDescription("Marks this moment in the recording.")
  static var openAppWhenRun: Bool = false

  func perform() async throws -> some IntentResult {
    SkjaldSystemAction.request("mark_requested")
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
struct SkjaldShortcuts: AppShortcutsProvider {
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: StartRecordingControlIntent(),
      phrases: ["Start recording in \(.applicationName)", "Record a meeting with \(.applicationName)"],
      shortTitle: "Start recording",
      systemImageName: "waveform"
    )
    AppShortcut(
      intent: StopAndWriteUpIntent(),
      phrases: ["Stop and write up in \(.applicationName)", "Stop recording in \(.applicationName)"],
      shortTitle: "Stop and write up",
      systemImageName: "stop.circle"
    )
    AppShortcut(
      intent: AddMarkIntent(),
      phrases: ["Add a mark in \(.applicationName)", "Mark this moment in \(.applicationName)"],
      shortTitle: "Add a mark",
      systemImageName: "flag"
    )
    AppShortcut(
      intent: SendLastOutcomeIntent(),
      phrases: ["Send the last outcome from \(.applicationName)", "Send my last outcome with \(.applicationName)"],
      shortTitle: "Send the last outcome",
      systemImageName: "paperplane"
    )
  }
}
