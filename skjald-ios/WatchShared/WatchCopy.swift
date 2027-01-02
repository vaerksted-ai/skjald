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
}

enum WatchCopy {
  /// The text in the wrist's language. The English text is the key; a text with no Danish line shows in
  /// English, and the check in `scripts/test-watch-logic.sh` fails for any `WatchCopy.t("...")` that has none.
  static func t(_ english: String, in language: WatchLanguage = .current) -> String {
    language == .danish ? (danish[english] ?? english) : english
  }

  /// "2 of 3 agreed".
  static func agreed(_ agreed: Int, of total: Int, in language: WatchLanguage = .current) -> String {
    language == .danish ? "\(agreed) af \(total) har sagt ja" : "\(agreed) of \(total) agreed"
  }

  /// "Stopped after 41:08. Saved." The note under Record after a recording stopped on its own.
  static func endedEarly(at clock: String, in language: WatchLanguage = .current) -> String {
    language == .danish ? "Stoppede efter \(clock). Gemt." : "Stopped after \(clock). Saved."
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

  /// English text to Danish. Every screen, button, notice and failure line on the wrist. Wording is the
  /// phone's: referat for the write-up, optag for record, telefon for the phone.
  static let danish: [String: String] = [
    // Start
    "Record": "Optag",
    "Said it": "Sagt",
    // Status row under Record
    "Waiting for iPhone": "Venter p\u{E5} iPhone",
    "Writing up": "Skrives op",
    "Ready": "Klar",
    // Recording
    "Paused": "Pause",
    "Continue": "Forts\u{E6}t",
    "Hold to stop": "Hold for stop",
    "Recording is paused. Continue recording": "Optagelsen er sat p\u{E5} pause. Forts\u{E6}t optagelsen",
    "Stop recording": "Stop optagelsen",
    "Resume recording": "Forts\u{E6}t optagelsen",
    "Pause recording": "S\u{E6}t optagelsen p\u{E5} pause",
    // Status row: on its way to the phone, and sent
    "Sending": "Sender",
    "Sent": "Sendt",
    // Strict rules
    "Everyone must agree": "Alle skal sige ja",
    "Ask on iPhone": "Sp\u{F8}rg p\u{E5} iPhone",
    "Start": "Start",
    "Cancel": "Annuller",
    // Failures
    "Open Skjald on your iPhone first.": "\u{C5}bn f\u{F8}rst Skjald p\u{E5} din iPhone.",
    "Allow mic in Settings": "Tillad mikrofon i Indstillinger",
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
