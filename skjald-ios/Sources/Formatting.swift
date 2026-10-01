import SwiftUI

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

/// Sessions grouped by calendar day, newest first (the core already sorts them).
struct DayGroup {
    let title: String
    let sessions: [TimelineSession]

    static func group(_ sessions: [TimelineSession], calendar: Calendar = .current, now: Date = Date()) -> [DayGroup] {
        var order: [String] = []
        var buckets: [String: [TimelineSession]] = [:]
        for s in sessions {
            let title = label(for: Formatting.date(s.startedAt), calendar: calendar, now: now)
            if buckets[title] == nil { order.append(title) }
            buckets[title, default: []].append(s)
        }
        return order.map { DayGroup(title: $0, sessions: buckets[$0] ?? []) }
    }

    private static func label(for date: Date?, calendar: Calendar, now: Date) -> String {
        guard let date else { return "Earlier" }
        if calendar.isDate(date, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return "Yesterday"
        }
        return date.formatted(.dateTime.weekday(.wide).day().month(.wide))
    }
}
