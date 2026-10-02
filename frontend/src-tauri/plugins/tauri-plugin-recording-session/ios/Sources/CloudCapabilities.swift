import Foundation

/// What this build is signed to do, read once from `embedded.mobileprovision`. A free Personal
/// Team's profile has neither Sign in with Apple nor push, so asking would only fail; this lets
/// the code say so (or skip silently) instead. See docs/DEVICE_TESTING.md section 11.
///
/// `environment` is the APNs environment the token belongs to: the profile's `aps-environment`
/// (`development` for Xcode / development-profile builds), else `production` (App Store and
/// TestFlight builds carry no profile and are always production).
enum SkjaldCapabilities {
  static let current: SkjaldCloudLogic.Capabilities = {
    var data: Data?
    if let path = Bundle.main.path(forResource: "embedded", ofType: "mobileprovision") {
      data = try? Data(contentsOf: URL(fileURLWithPath: path))
    }
    #if targetEnvironment(simulator)
    let simulator = true
    #else
    let simulator = false
    #endif
    return SkjaldCloudLogic.capabilities(provision: data, isSimulator: simulator)
  }()

  /// Push is possible: the profile (or, for App Store builds, the absence of one) says so.
  static var push: Bool { current.apsEnvironment != nil }
  static var environment: String { current.apsEnvironment ?? "production" }
}
