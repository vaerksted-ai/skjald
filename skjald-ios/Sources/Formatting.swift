import SwiftUI
import UIKit

/// The status word the core gives each session, as a label.
enum StatusLabel: String {
    case sent, watch, imported, partial, writing, new

    var text: String {
        switch self {
        case .sent: return "Sent"
        case .watch: return "Watch"
        case .imported: return "Imported"
        case .partial: return "Unfinished"
        case .writing: return "Writing…"
        case .new: return "New"
        }
    }

    var tint: Color {
        switch self {
        case .partial: return .orange
        case .writing: return .blue
        case .new: return .pink
        case .sent: return .green
        case .watch, .imported: return .secondary
        }
    }
}

enum Formatting {
    private static let withFraction: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()
    private static let plain = ISO8601DateFormatter()

    static func date(_ rfc3339: String) -> Date? {
        plain.date(from: rfc3339) ?? withFraction.date(from: rfc3339)
    }

    static func duration(_ seconds: Double) -> String {
        let minutes = Int((seconds / 60).rounded())
        if minutes < 1 { return "under a minute" }
        if minutes < 60 { return "\(minutes) min" }
        let h = minutes / 60, m = minutes % 60
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    static func subtitle(for session: TimelineSession) -> String {
        var parts: [String] = []
        if let start = date(session.startedAt) {
            parts.append(start.formatted(date: .abbreviated, time: .shortened))
        }
        if let d = session.duration, d > 0 { parts.append(duration(d)) }
        return parts.joined(separator: " · ")
    }
}

/// "phone" / "iPad" (the web's `deviceWordNow()`): copy says the device's own name.
func deviceWordNow() -> String {
    UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "phone"
}

extension Error {
    /// The sentence to show a person for a failure. The core's message is engine text, so a core failure says its
    /// cause instead ("the phone ran out of memory"); the engine's own words stay in Settings > Diagnostics
    /// (`technicalText`). The app's own errors already say what a person can do ("A call is in progress on this
    /// phone. Skjald can't record while the call has the microphone."), so their sentence is kept as it is.
    var skjaldText: String {
        if let e = self as? SkjaldError, case .Failed = e { return FailureText.clause(technicalText) }
        return technicalText
    }

    /// The engine's own words, for Settings > Diagnostics. UniFFI's generated `SkjaldError.errorDescription` is the
    /// debug reflection ("Skjald_Native.SkjaldError.Failed(message: ...)"), so the message inside is used instead.
    var technicalText: String {
        if let e = self as? SkjaldError, case .Failed(let message) = e { return message }
        return (self as? LocalizedError)?.errorDescription ?? String(describing: self)
    }
}
