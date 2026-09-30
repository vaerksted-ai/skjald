import Foundation
import HealthKit
import WatchKit

/// Spike switches, set from the idle screen, so one build answers two open questions on a
/// real watch: does a single CAF survive a kill better than chunked m4a, and does a workout
/// session keep recording alive with the wrist down (and what does it cost in battery).
/// Not product settings: they go once the answers are in.
enum Experiment {
  static let singleCAFKey = "experiment.singleCAF"
  static let workoutKey = "experiment.workout"
  static let lastRunKey = "experiment.lastRun"
  static let lastRecoveryKey = "experiment.lastRecovery"

  static var singleCAF: Bool { UserDefaults.standard.bool(forKey: singleCAFKey) }
  static var workout: Bool { UserDefaults.standard.bool(forKey: workoutKey) }

  static var lastRun: String { UserDefaults.standard.string(forKey: lastRunKey) ?? "" }
  static var lastRecovery: String { UserDefaults.standard.string(forKey: lastRecoveryKey) ?? "" }

  static func setLastRecovery(_ text: String) { UserDefaults.standard.set(text, forKey: lastRecoveryKey) }
  static func setLastRun(_ text: String) { UserDefaults.standard.set(text, forKey: lastRunKey) }
}

/// Keeps the app running with the wrist down by holding an `HKWorkoutSession`. It records no
/// workout data. Whether App Review accepts this for a non-workout app is unknown.
final class WorkoutKeepAlive {
  private let store = HKHealthStore()
  private var session: HKWorkoutSession?

  func start() async {
    guard HKHealthStore.isHealthDataAvailable() else { return }
    let type = HKObjectType.workoutType()
    try? await store.requestAuthorization(toShare: [type], read: [])
    let configuration = HKWorkoutConfiguration()
    configuration.activityType = .other
    configuration.locationType = .indoor
    guard let session = try? HKWorkoutSession(healthStore: store, configuration: configuration) else { return }
    self.session = session
    session.startActivity(with: Date())
  }

  func stop() {
    session?.end()
    session = nil
  }
}

/// Battery at the start and end of a recording, for the one-line result shown afterwards.
enum BatteryProbe {
  static func level() -> Int {
    WKInterfaceDevice.current().isBatteryMonitoringEnabled = true
    return Int((WKInterfaceDevice.current().batteryLevel * 100).rounded())
  }
}
