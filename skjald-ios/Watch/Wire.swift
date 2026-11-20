import Foundation

/// The wire format shared with the phone. `tauri-plugin-watch-capture`'s `WatchWire` has its
/// own copy of these strings: the two sides share a format, not code.
enum Wire {
  // MARK: Recording metadata (watch -> phone, attached to each transferred chunk)
  static let id = "id"
  static let startedAtMs = "startedAtMs"
  static let durationSeconds = "durationSeconds"
  static let markersSeconds = "markersSeconds"
  /// Position of this chunk (0-based) and how many the recording has.
  static let chunkIndex = "chunkIndex"
  static let chunkCount = "chunkCount"
  /// The positions of the chunks the recording is made of (one may be missing: it was unreadable).
  static let chunkIndices = "chunkIndices"
  /// What was agreed before this recording started: the phone turns it into the consent record.
  static let consentRequestId = "consentRequestId"
  static let announcedAtMs = "announcedAtMs"
  static let announceLine = "announceLine"

  // MARK: Phone -> watch (`transferUserInfo`)
  static let acknowledged = "acknowledged"
  /// The write-up of this watch recording is finished. Value: the watch recording id.
  static let outcomeReady = "outcomeReady"
  static let meetingId = "meetingId"
  static let title = "title"

  // MARK: Phone -> watch (`updateApplicationContext`: the latest state, not a history)
  static let ctxAnnounce = "announce"
  static let ctxStrict = "strict"
  static let ctxAnnounceLine = "announceLine"
  static let ctxShowReminders = "showReminders"
  static let ctxUploadFromWatch = "uploadFromWatch"
  /// "device" | "cloud" | "ask": what really happens to the audio (Rust `effective`), or that the
  /// phone decides per meeting.
  static let ctxProcessOn = "processOn"
  static let ctxNextTitle = "nextTitle"
  static let ctxNextStartMs = "nextStartMs"
  static let ctxNextPlace = "nextPlace"
  /// Bool: the phone's meeting gate is open. False means the next meeting needs a plan: the watch does not start a take.
  static let ctxMeetingsOpen = "meetingsOpen"
  /// Latest consent card progress: `{requestId, agreed, total}`.
  static let ctxConsent = "consent"

  // MARK: Watch -> phone (`sendMessage` with `kind`, and `updateApplicationContext`)
  static let kind = "kind"
  /// `transferUserInfo`: the recording has stopped. Chunks are sent as each minute closes, so this is what tells
  /// the phone which ones to wait for, how long it was and where the markers are.
  static let kindRecordingFinished = "recording_finished"
  static let kindConsentRequest = "consent_request"
  static let kindConsentCancel = "consent_cancel"
  static let kindOpenSession = "open_session"
  static let requestId = "requestId"
  static let agreed = "agreed"
  static let total = "total"
  /// Watch state the phone shows under Settings > Apple Watch.
  static let queueCount = "queueCount"
  static let queueBytes = "queueBytes"
}
