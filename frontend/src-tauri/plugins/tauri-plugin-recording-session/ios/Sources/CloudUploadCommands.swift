import Tauri
import UIKit

private struct CloudStartArgs: Decodable {
  let key: String
  let baseUrl: String
  let token: String
  let audioPath: String
  let metadata: String
  /// `X-Skjald-Client: ios/<version>`, from Rust (`cloud_client::client_header()`). Optional so an older caller still works.
  let clientHeader: String?
}
private struct CloudKeyArgs: Decodable { let key: String }
private struct CloudWaitArgs: Decodable {
  let key: String
  let afterSeq: Int
  let timeoutMs: Int
}

private func asJson(_ d: [String: Any]) -> JsonObject { d.mapValues { Optional($0) } }

/// Skjald Cloud background upload commands (see `CloudUploader.swift`). Called from the app's Rust
/// (`cloud_upload_ios.rs`) only.
extension RecordingSessionPlugin {
  @objc public func cloudUploadStart(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CloudStartArgs.self)
    // Building the body copies the whole recording: off the caller's thread-of-record, but the
    // command still resolves only once the system has the task.
    DispatchQueue.global(qos: .userInitiated).async {
      do {
        let snap = try SkjaldCloudUploader.shared.start(
          key: args.key, baseURL: args.baseUrl, token: args.token, audioPath: args.audioPath,
          metadataJSON: args.metadata, clientHeader: args.clientHeader ?? "")
        invoke.resolve(asJson(snap))
      } catch {
        invoke.reject("\(error)")
      }
    }
  }

  @objc public func cloudUploadWait(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CloudWaitArgs.self)
    SkjaldCloudUploader.shared.wait(key: args.key, afterSeq: args.afterSeq, timeoutMs: args.timeoutMs) {
      invoke.resolve(asJson($0))
    }
  }

  @objc public func cloudUploadCancel(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CloudKeyArgs.self)
    SkjaldCloudUploader.shared.cancel(key: args.key)
    invoke.resolve([:])
  }

  /// `{ "found": false }` or `{ "found": true, ...entry }`; a finished/failed entry is forgotten.
  @objc public func cloudUploadTake(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CloudKeyArgs.self)
    if var snap = SkjaldCloudUploader.shared.take(key: args.key) {
      snap["found"] = true
      invoke.resolve(asJson(snap))
    } else {
      invoke.resolve(["found": false])
    }
  }

  /// Every entry the uploader still holds (not removed).
  @objc public func cloudUploadList(_ invoke: Invoke) {
    invoke.resolve(["entries": SkjaldCloudUploader.shared.list()])
  }
}
