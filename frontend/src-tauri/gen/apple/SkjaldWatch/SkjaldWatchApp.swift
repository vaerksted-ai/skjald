import SwiftUI

@main
struct SkjaldWatchApp: App {
  @StateObject private var recorder = Recorder()
  @StateObject private var transfer = Transfer.shared

  init() {
    ReminderNotifications.shared.install()
  }

  var body: some Scene {
    WindowGroup {
      ContentView()
        .environmentObject(recorder)
        .environmentObject(transfer)
        // The complication opens skjaldwatch://record: straight into the record flow.
        .onOpenURL { Launcher.shared.handle(url: $0) }
        .task {
          transfer.activate()
          await Recorder.recoverInterrupted()
          transfer.sendPending()
        }
    }
  }
}
