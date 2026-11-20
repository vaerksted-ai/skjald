import Foundation

/// The phone's latest word on settings the watch needs (`updateApplicationContext`). Kept on
/// disk so a cold launch with the phone away still knows the rules.
struct PhoneContext: Equatable {
  var announce = true
  var strict = false
  var announceLine = "I am recording this meeting with Skjald."
  var showReminders = true
  var uploadFromWatch = false
  /// Where the phone writes meetings up; `.device` until the phone says otherwise.
  var processOn: ProcessOn = .device
  /// The phone's meeting gate (free meetings, the entry plan's month). Open until the phone says otherwise, so a
  /// watch that has never heard from the phone, or an older phone app, records as before.
  var meetingsOpen = true

  var processOnCloud: Bool { processOn == .cloud }

  var rules: ConsentRules { ConsentRules(announce: announce, strict: strict) }

  private static let key = "phoneContext"

  init() {
    if let raw = UserDefaults.standard.dictionary(forKey: Self.key) { apply(raw) }
  }

  mutating func apply(_ raw: [String: Any]) {
    if let v = raw[Wire.ctxAnnounce] as? Bool { announce = v }
    if let v = raw[Wire.ctxStrict] as? Bool { strict = v }
    if let v = raw[Wire.ctxAnnounceLine] as? String, !v.isEmpty { announceLine = v }
    if let v = raw[Wire.ctxShowReminders] as? Bool { showReminders = v }
    if let v = raw[Wire.ctxUploadFromWatch] as? Bool { uploadFromWatch = v }
    if let v = raw[Wire.ctxProcessOn] as? String { processOn = ProcessOn(context: v) }
    if let v = raw[Wire.ctxMeetingsOpen] as? Bool { meetingsOpen = v }
  }

  func save(_ raw: [String: Any]) {
    let keep = [Wire.ctxAnnounce, Wire.ctxStrict, Wire.ctxAnnounceLine, Wire.ctxShowReminders, Wire.ctxUploadFromWatch, Wire.ctxProcessOn, Wire.ctxMeetingsOpen]
    UserDefaults.standard.set(raw.filter { keep.contains($0.key) }, forKey: Self.key)
  }
}

/// Progress of the participant card on the phone.
struct ConsentProgress: Equatable {
  var requestId: String
  var agreed: Int
  var total: Int
}

/// A write-up the phone has finished for a recording this watch sent.
struct ReadyInfo: Equatable {
  var watchId: String
  var meetingId: String
  var title: String
}
