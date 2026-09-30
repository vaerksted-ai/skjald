import SwiftUI

@main
struct SkjaldWatchApp: App {
  @StateObject private var recorder = Recorder()
  @StateObject private var transfer = Transfer.shared

  var body: some Scene {
    WindowGroup {
      ContentView()
        .environmentObject(recorder)
        .environmentObject(transfer)
        .task {
          transfer.activate()
          await Recorder.recoverInterrupted()
          transfer.sendPending()
        }
    }
  }
}
