import Foundation

/// The language of the wrist. The watch app and its complication carry no string catalog, so the words
/// the person reads live here, in English and Danish, and the first of the watch's languages that is
/// Danish or English picks one (English otherwise). Same rule as `RecordFlow.blockedText`, which also
/// has Swedish; the phone's Swedish is not on the wrist yet.
///
/// Plain Swift with no watchOS dependency, so `scripts/test-watch-logic.sh` checks it on the Mac.
enum WatchLanguage: Equatable {
  case english, danish

  static func pick(from tags: [String]) -> WatchLanguage {
    for tag in tags {
      let code = tag.lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? ""
      switch code {
      case "da": return .danish
      case "en": return .english
      default: continue
      }
    }
    return .english
  }

  static var current: WatchLanguage { pick(from: Locale.preferredLanguages) }

  /// For numbers: Danish writes 1,5 MB, English 1.5 MB.
  var locale: Locale { Locale(identifier: self == .danish ? "da_DK" : "en_US") }
}

enum WatchCopy {
  /// The text in the wrist's language. The English text is the key; a text with no Danish line shows in
  /// English, and the check in `scripts/test-watch-logic.sh` fails for any `WatchCopy.t("...")` that has none.
  static func t(_ english: String, in language: WatchLanguage = .current) -> String {
    language == .danish ? (danish[english] ?? english) : english
  }

  /// "1 mark", "2 marks".
  static func marks(_ n: Int, in language: WatchLanguage = .current) -> String {
    switch language {
    case .danish: return "\(n) \(n == 1 ? "markering" : "markeringer")"
    case .english: return "\(n) \(n == 1 ? "mark" : "marks")"
    }
  }

  /// "2 of 3 agreed".
  static func agreed(_ agreed: Int, of total: Int, in language: WatchLanguage = .current) -> String {
    language == .danish ? "\(agreed) af \(total) har sagt ja" : "\(agreed) of \(total) agreed"
  }

  /// "3 in queue".
  static func inQueue(_ n: Int, in language: WatchLanguage = .current) -> String {
    language == .danish ? "\(n) i k\u{F8}" : "\(n) in queue"
  }

  /// "1.2 MB of 3.4 MB".
  static func sizeOf(_ done: String, _ total: String, in language: WatchLanguage = .current) -> String {
    language == .danish ? "\(done) af \(total)" : "\(done) of \(total)"
  }

  /// "42 min saved".
  static func minutesSaved(_ minutes: Int, in language: WatchLanguage = .current) -> String {
    language == .danish ? "\(minutes) min gemt" : "\(minutes) min saved"
  }

  /// "2 minutes 1 second", read out by VoiceOver.
  static func spokenTime(minutes m: Int, seconds s: Int, in language: WatchLanguage = .current) -> String {
    switch language {
    case .danish: return "\(m) \(m == 1 ? "minut" : "minutter") \(s) \(s == 1 ? "sekund" : "sekunder")"
    case .english: return "\(m) \(m == 1 ? "minute" : "minutes") \(s) \(s == 1 ? "second" : "seconds")"
    }
  }

  /// "1.5 MB" (Danish "1,5 MB").
  static func megabytes(_ bytes: Int64, in language: WatchLanguage = .current) -> String {
    String(format: "%.1f MB", locale: language.locale, Double(bytes) / 1_048_576)
  }

  /// English text to Danish. Every screen, button, notice and failure line on the wrist. Wording is the
  /// phone's: referat for the write-up, optag for record, telefon for the phone.
  static let danish: [String: String] = [
    // Idle
    "Record": "Optag",
    "Everyone must agree before it records.": "Alle skal sige ja, f\u{F8}r der optages.",
    "Announce before recording is on.": "Du skal sige det h\u{F8}jt, f\u{F8}r der optages.",
    // Consent
    "Tell the room": "Sig det til rummet",
    "Said it, start": "Sagt, start",
    "Everyone must agree": "Alle skal sige ja",
    "Participants confirm on your iPhone first.": "Deltagerne bekr\u{E6}fter f\u{F8}rst p\u{E5} din iPhone.",
    "Ask on iPhone": "Sp\u{F8}rg p\u{E5} iPhone",
    "Asking on your iPhone.": "Sp\u{F8}rger p\u{E5} din iPhone.",
    "Start recording": "Start optagelse",
    "Waiting\u{2026}": "Venter\u{2026}",
    "Cancel": "Annuller",
    // Recording
    "PAUSED": "PAUSE",
    "REC": "REC",
    "Mark this moment": "Mark\u{E9}r dette \u{F8}jeblik",
    "Paused. Tap to continue": "P\u{E5} pause. Tryk for at forts\u{E6}tte",
    "Recording is paused. Continue recording": "Optagelsen er sat p\u{E5} pause. Forts\u{E6}t optagelsen",
    "Paused": "P\u{E5} pause",
    "Tap the wave to mark": "Tryk p\u{E5} b\u{F8}lgen for at markere",
    "Saved on watch": "Gemt p\u{E5} uret",
    "Hold to stop": "Hold nede for at stoppe",
    "Stop recording": "Stop optagelsen",
    "Resume recording": "Forts\u{E6}t optagelsen",
    "Pause recording": "S\u{E6}t optagelsen p\u{E5} pause",
    // Queue
    "Waiting for iPhone": "Venter p\u{E5} iPhone",
    "Sends when your phone is in range.": "Sendes, n\u{E5}r din telefon er i n\u{E6}rheden.",
    "Uploading": "Uploader",
    "Sending to iPhone": "Sender til iPhone",
    "You can lower your wrist. It keeps going.": "Du kan s\u{E6}nke armen. Det forts\u{E6}tter.",
    "Sent to iPhone": "Sendt til iPhone",
    "Sent": "Sendt",
    "It is being written up on your phone.": "Referatet skrives p\u{E5} din telefon.",
    "Being written up in Skjald Cloud.": "Referatet skrives i Skjald Cloud.",
    "Your phone writes it up.": "Din telefon skriver referatet.",
    "Ready on iPhone": "Klar p\u{E5} iPhone",
    "Write-up finished. Open it on your phone.": "Referatet er f\u{E6}rdigt. \u{C5}bn det p\u{E5} din telefon.",
    "Open on iPhone": "\u{C5}bn p\u{E5} iPhone",
    "Done": "F\u{E6}rdig",
    // Failures
    "Open Skjald on your iPhone first.": "\u{C5}bn f\u{F8}rst Skjald p\u{E5} din iPhone.",
    "Allow the microphone in Settings.": "Tillad mikrofonen i Indstillinger.",
    "Not enough space on the watch.": "Ikke nok plads p\u{E5} uret.",
    "Could not start.": "Kunne ikke starte.",
    // Notices
    "Recording ended early": "Optagelsen sluttede for tidligt",
    "Under 1 min saved": "Under 1 min gemt",
    "Recording paused": "Optagelsen er sat p\u{E5} pause",
    "Something took the microphone. Tap to continue. What was said until then is saved.":
      "Noget andet overtog mikrofonen. Tryk for at forts\u{E6}tte. Det, der er sagt indtil nu, er gemt.",
    // Meeting reminder actions
    "Not now": "Ikke nu",
    // Complication
    "Tap to record": "Tryk for at optage",
    "Record with Skjald": "Optag med Skjald",
    "Starts a recording. Shows your next meeting.": "Starter en optagelse. Viser dit n\u{E6}ste m\u{F8}de.",
  ]
}
