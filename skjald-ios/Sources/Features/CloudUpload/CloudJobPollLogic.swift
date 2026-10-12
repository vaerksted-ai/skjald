import Foundation

/// The pure rules of the background poll (no UIKit, so `scripts/test-cloud-upload.sh` runs them on the
/// Mac). The same reading of `GET /v1/jobs/{id}` as the Tauri app's `SkjaldCloudLogic`.
enum CloudJobPollLogic {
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
