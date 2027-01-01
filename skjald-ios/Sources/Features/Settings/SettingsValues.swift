import Foundation

/// The grey values at the right of the Settings rows that are not in `SettingsCopy`: the models in use, where write-ups
/// happen, the size of the models, reminders, speakers, diagnostics and the plan. Foundation only, so
/// `scripts/test-settings-values.sh` runs them on the Mac.
enum SettingsValues {
    /// "Whisper large", "Whisper small", "Parakeet", "Hviske": the speech model in use, in the words of the Models page.
    static func speechName(provider: String?, model: String?) -> String? {
        guard let provider, let model, !provider.isEmpty else { return nil }
        switch provider {
        case "parakeet": return "Parakeet"
        case "hviske": return "Hviske"
        default:
            switch model {
            case "large-v3-turbo-q5_0", "large-v3-turbo", "large-v3", "large-v3-q5_0": return "Whisper large"
            case "small-q5_1", "small": return "Whisper small"
            default: return "Whisper \(model)"
            }
        }
    }

    /// "Qwen 3.5 2B (Balanced)" -> "Qwen 3.5 2B": the Writer without the catalogue's tag.
    static func writerName(displayName: String?) -> String? {
        guard let displayName, !displayName.isEmpty else { return nil }
        if let open = displayName.firstIndex(of: "(") {
            let head = displayName[..<open].trimmingCharacters(in: .whitespaces)
            return head.isEmpty ? displayName : head
        }
        return displayName
    }

    /// "Whisper large · Qwen 3.5 2B · 1.6 GB": the models in use and, when any are on the phone, their size (the Models page
    /// carries the storage bar, so there is no separate Storage row). Nothing chosen: "None yet", or "None needed" while
    /// write-ups are Cloud only.
    static func modelsValue(speech: String?, writer: String?, cloudOnly: Bool, bytes: UInt64 = 0) -> String {
        let names = [speech, writer].compactMap { $0 }
        if names.isEmpty { return cloudOnly ? "None needed" : "None yet" }
        let parts = bytes == 0 ? names : names + [storageValue(bytes: bytes)]
        return parts.joined(separator: " \u{00B7} ")
    }

    /// The core's `cloud_process_on().chosen`, said in words. A value this build does not know is not guessed at.
    static func writeUpValue(chosen: String, deviceWord: String) -> String {
        switch chosen {
        case "device": return "On this \(deviceWord)"
        case "ask": return "Ask each time"
        case "cloud": return "Skjald Cloud"
        case "cloud_only": return "Skjald Cloud only"
        default: return "Set in Skjald Cloud"
        }
    }

    /// "1.8 GB", "547 MB", or "None" while no model is on the phone.
    static func storageValue(bytes: UInt64) -> String {
        bytes == 0 ? "None" : ModelDownloadRules.formatBytes(bytes)
    }

    /// "5 min before", or "Off": the meeting reminder's lead time (the core's `NotificationPrefs.reminder`).
    static func remindersValue(_ reminder: String) -> String {
        switch reminder {
        case "off", "": return "Off"
        default: return "\(reminder) min before"
        }
    }

    /// "Apple · 5 min before", "Off": the calendars in use and the reminder lead, in one row. Reminders only make sense with
    /// a calendar, so with none connected the row says what the calendar says and nothing more.
    static func calendarAndReminders(calendar: String, reminders: String) -> String {
        guard !calendar.isEmpty else { return "" }
        if calendar == "Off" || reminders.isEmpty || reminders == "Off" { return calendar }
        return "\(calendar) \u{00B7} \(reminders)"
    }

    /// "6 saved", or "None": the voices that carry a name.
    static func speakersValue(named: Int) -> String { named == 0 ? "None" : "\(named) saved" }

    /// "3×": how often a saved word was corrected, shown beside it. Nothing for a word never corrected.
    static func correctedNote(_ times: Int64) -> String? { times > 0 ? "\(times)\u{00D7}" : nil }

    /// "Bergman, corrected 3 times": what VoiceOver reads for a saved word.
    static func wordSpoken(term: String, corrected: Int64) -> String {
        corrected > 0 ? "\(term), corrected \(corrected) \(corrected == 1 ? "time" : "times")" : term
    }

    /// "12 entries", or "Empty".
    static func diagnosticsValue(entries: Int) -> String {
        entries == 0 ? "Empty" : "\(entries) \(entries == 1 ? "entry" : "entries")"
    }
}
