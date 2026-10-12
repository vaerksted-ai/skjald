import Foundation
import WatchKit

/// Spike switch, set from the idle screen of a debug build: does a single CAF survive a kill better
/// than chunked m4a (and what does a recording cost in battery). Not a product setting: it goes once
/// the answer is in. (An earlier switch tried an HKWorkoutSession to stay alive with the wrist down;
/// it was removed because HealthKit is for health and fitness, and background recording now relies
/// on the `audio` background mode instead.)
enum Experiment {
  static let singleCAFKey = "experiment.singleCAF"
  static let lastRunKey = "experiment.lastRun"
  static let lastRecoveryKey = "experiment.lastRecovery"

  static var singleCAF: Bool { UserDefaults.standard.bool(forKey: singleCAFKey) }

  static var lastRun: String { UserDefaults.standard.string(forKey: lastRunKey) ?? "" }
  static var lastRecovery: String { UserDefaults.standard.string(forKey: lastRecoveryKey) ?? "" }

  static func setLastRecovery(_ text: String) { UserDefaults.standard.set(text, forKey: lastRecoveryKey) }
  static func setLastRun(_ text: String) { UserDefaults.standard.set(text, forKey: lastRunKey) }
}

/// Battery at the start and end of a recording, for the one-line result shown afterwards.
enum BatteryProbe {
  static func level() -> Int {
    WKInterfaceDevice.current().isBatteryMonitoringEnabled = true
    return Int((WKInterfaceDevice.current().batteryLevel * 100).rounded())
  }
}
