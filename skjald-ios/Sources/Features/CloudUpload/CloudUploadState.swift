import Foundation

/// One upload the system holds, as it is written to `state.json` (the bearer token never is: it lives
/// only in the request the system keeps for the task). Pure data and rules, so
/// `scripts/test-cloud-upload.sh` runs them on the Mac.
struct CloudUploadEntry: Codable, Equatable {
    enum State: String, Codable { case uploading, finished, failed }

    var key: String
    var audioPath: String
    var bodyPath: String
    var state: State = .uploading
    var httpStatus: Int?
    var responseBody: String?
    var error: String?
    var retryable = false
}

/// What `CloudUploader.adopt` answers, before it is mapped onto the core's `CloudAdoption`.
enum CloudUploadOutcome: Equatable {
    case finished(status: Int, body: String?)
    case failed(message: String)
    case stillUploading
    case lost
}

enum CloudUploadRules {
    static let interrupted = "The upload was interrupted. It will be restarted."
    static let failed = "The upload failed."

    /// A live upload of the same recording is attached to, not restarted. A failed one starts again.
    static func attaches(existing: CloudUploadEntry?, audioPath: String) -> Bool {
        guard let existing else { return false }
        return existing.audioPath == audioPath && existing.state != .failed
    }

    /// What became of an entry. A finished or failed one is read once and forgotten by the caller.
    static func outcome(of entry: CloudUploadEntry?) -> CloudUploadOutcome {
        guard let entry else { return .lost }
        switch entry.state {
        case .uploading: return .stillUploading
        case .finished:
            guard let status = entry.httpStatus else { return .failed(message: failed) }
            return .finished(status: status, body: entry.responseBody)
        case .failed: return .failed(message: entry.error ?? failed)
        }
    }

    /// A transfer iOS cancelled and we did not ask for is the person force-quitting the app: the audio
    /// is untouched, so starting again is safe. Anything else carries its own sentence.
    static func failure(code: Int?, localized: String?) -> (message: String, retryable: Bool) {
        let cancelled = code == NSURLErrorCancelled
        return (cancelled ? interrupted : (localized ?? failed), cancelled)
    }
}
