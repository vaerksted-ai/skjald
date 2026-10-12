import CryptoKit
import Foundation

/// The pure parts of the Skjald Cloud account layer (Sign in with Apple, push, background poll):
/// no UIKit, so `frontend/scripts/test-cloud-account-logic.sh` compiles and runs it on the Mac.
enum SkjaldCloudLogic {
  // MARK: Nonce

  private static let nonceAlphabet = Array("0123456789ABCDEFGHIJKLMNOPQRSTUVXYZabcdefghijklmnopqrstuvwxyz-._")

  /// A fresh random nonce from the system's CSPRNG. Sent to the service as `rawNonce`; Apple gets
  /// its SHA-256 hex (`sha256Hex`) and echoes that in the identity token's `nonce` claim.
  static func randomNonce(length: Int = 32) throws -> String {
    precondition(length > 0)
    var result = ""
    while result.count < length {
      var bytes = [UInt8](repeating: 0, count: 16)
      guard SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess else {
        throw NSError(domain: "skjald.cloud", code: 1, userInfo: [NSLocalizedDescriptionKey: "No secure random source"])
      }
      for b in bytes where result.count < length {
        // Rejection sampling: no modulo bias.
        if Int(b) < nonceAlphabet.count * (256 / nonceAlphabet.count) { result.append(nonceAlphabet[Int(b) % nonceAlphabet.count]) }
      }
    }
    return result
  }

  static func sha256Hex(_ input: String) -> String {
    SHA256.hash(data: Data(input.utf8)).map { String(format: "%02x", $0) }.joined()
  }

  // MARK: Push token

  /// The APNs device token as lowercase hex, which is what the service expects.
  static func hex(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }

  // MARK: Capabilities (from the embedded provisioning profile)

  struct Capabilities: Equatable {
    /// An `embedded.mobileprovision` was found (development / ad-hoc / Personal Team builds).
    /// App Store and TestFlight builds have none; the Simulator has none either.
    var hasProvision: Bool
    var appleSignIn: Bool
    var apsEnvironment: String?
  }

  /// Parses the plist embedded in a `.mobileprovision` (a CMS blob with the XML inside).
  static func entitlements(inProvision data: Data) -> [String: Any]? {
    guard let start = data.range(of: Data("<?xml".utf8)),
      let end = data.range(of: Data("</plist>".utf8), options: [], in: start.lowerBound..<data.endIndex)
    else { return nil }
    let xml = data.subdata(in: start.lowerBound..<end.upperBound)
    guard let plist = try? PropertyListSerialization.propertyList(from: xml, options: [], format: nil) as? [String: Any]
    else { return nil }
    return plist["Entitlements"] as? [String: Any]
  }

  /// What this build can do. With no profile (App Store / TestFlight) the entitlements are in the
  /// signature and cannot be read here, so a device build is assumed capable and a missing
  /// capability shows up as the system's own failure instead (mapped to the same message).
  static func capabilities(provision: Data?, isSimulator: Bool) -> Capabilities {
    guard let provision, let ent = entitlements(inProvision: provision) else {
      return Capabilities(hasProvision: false, appleSignIn: true, apsEnvironment: isSimulator ? nil : "production")
    }
    let aps = ent["aps-environment"] as? String
    return Capabilities(hasProvision: true, appleSignIn: ent["com.apple.developer.applesignin"] != nil, apsEnvironment: aps)
  }

  // MARK: Job status

  enum JobState: Equatable {
    case done, pending, gone, unauthorized, retryLater
  }

  /// How `GET /v1/jobs/{id}` reads. `failed` and `cancelled` count as `gone`: nothing more will
  /// happen, and a failure is not announced as "ready".
  static func jobState(httpStatus: Int, body: Data?) -> JobState {
    switch httpStatus {
    case 200:
      guard let body, let json = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
        let status = json["status"] as? String
      else { return .retryLater }
      switch status {
      case "done": return .done
      case "failed", "cancelled": return .gone
      default: return .pending
      }
    case 401, 403: return .unauthorized
    case 404, 410: return .gone
    default: return .retryLater
    }
  }

  /// Pending ids still to poll: not notified, no duplicates, order kept.
  static func idsToPoll(pending: [String], notified: Set<String>) -> [String] {
    var seen = Set<String>()
    return pending.filter { !notified.contains($0) && seen.insert($0).inserted }
  }
}
