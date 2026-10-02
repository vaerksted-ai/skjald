import Foundation
import Tauri
import UIKit

private struct PollArgs: Decodable {
  let baseUrl: String
  let token: String
  let jobIds: [String]
  let clientHeader: String
}

/// Skjald Cloud account commands: Sign in with Apple, the push token, the background poll.
/// Called from the app's Rust (`cloud_apple_ios.rs`, `cloud_push_ios.rs`) only.
extension RecordingSessionPlugin {
  /// Resolves `{ identityToken, rawNonce, authorizationCode? }`. Rejects with code `cancelled` / `not_available` / `failed`.
  @objc public func cloudAppleSignIn(_ invoke: Invoke) {
    DispatchQueue.main.async {
      SkjaldAppleSignIn.run { result in
        switch result {
        case .success(let ok):
          var reply: JsonObject = ["identityToken": ok.identityToken, "rawNonce": ok.rawNonce]
          if let code = ok.authorizationCode { reply["authorizationCode"] = code }
          invoke.resolve(reply)
        case .failure(let f): invoke.reject(f.message, code: f.code)
        }
      }
    }
  }

  /// Registers with APNs (when this build can) and answers `{ available, token?, environment }`.
  /// The token arrives asynchronously after the first registration: ask again later.
  @objc public func cloudPushStatus(_ invoke: Invoke) {
    DispatchQueue.main.async {
      SkjaldCloudPush.shared.registerNow()
      var reply: JsonObject = ["available": SkjaldCapabilities.push, "environment": SkjaldCapabilities.environment]
      if let current = SkjaldCloudPush.shared.current { reply["token"] = current.token }
      invoke.resolve(reply)
    }
  }

  @objc public func cloudPollConfigure(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PollArgs.self)
    SkjaldCloudPoll.configure(baseURL: args.baseUrl, token: args.token, jobIds: args.jobIds, clientHeader: args.clientHeader)
    invoke.resolve([:])
  }
}
