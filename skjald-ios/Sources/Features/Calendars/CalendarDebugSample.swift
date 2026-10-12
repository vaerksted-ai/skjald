#if DEBUG
import Foundation
import SQLite3

/// Debug-only: a Google and an Outlook account that look connected, and a few events from them, so
/// Settings > Meetings and Home's Today list can be seen in the Simulator without a real account
/// (launch with `-skjaldCalendarSample`). The connection rows are fake (tokens that do nothing); the
/// events are injected in `CalendarAccounts.upcoming`, so no request is made. Release builds do not
/// contain this.
enum CalendarDebugSample {
    static var arguments: [String] { ProcessInfo.processInfo.arguments }
    static var requested: Bool { arguments.contains("-skjaldCalendarSample") }

    /// Today's sample events: one the Record pill is on, one later, and a Google/Outlook pair that is the
    /// same meeting (it must show once).
    static func events(now: Date = Date()) -> [UpcomingEvent] {
        let soon = now.addingTimeInterval(9 * 60)
        let later = now.addingTimeInterval(3 * 3600)
        let kunde = UpcomingEvent(
            id: "ms-kunde", key: "k1", title: "Kunde: Nordic Freight", start: soon, source: "microsoft",
            attendees: ["Mette Hansen", "Jonas"], meetingLink: "https://teams.microsoft.com/l/meetup-join/1",
            sources: ["microsoft"])
        let designG = UpcomingEvent(
            id: "g-design", key: "k2", title: "Design review", start: later, source: "google",
            attendees: ["Ida"], sources: ["google"])
        let designM = UpcomingEvent(
            id: "ms-design", key: "k3", title: "design review", start: later, source: "microsoft",
            attendees: ["Ida", "Bo"], meetingLink: "https://meet.google.com/abc-defg-hij", sources: ["microsoft"])
        return EventMerger.combine([[kunde], [designG, designM]], limit: 20)
    }

    /// Writes the two connection rows into the database (the tables exist once the core has opened it).
    static func seedConnections(databaseAt url: URL, now: Date = Date()) throws {
        let iso = ISO8601DateFormatter()
        let expires = iso.string(from: now.addingTimeInterval(3600)), connected = iso.string(from: now.addingTimeInterval(-86400))
        let sql = """
        INSERT OR REPLACE INTO google_calendar_connection (id, google_account_email, access_token, refresh_token, token_expires_at, scope, connected_at)
          VALUES ('1', 'sebastian@gmail.com', 'sample', 'sample', '\(expires)', 'sample', '\(connected)');
        INSERT OR REPLACE INTO microsoft_calendar_connection (id, microsoft_account_email, access_token, refresh_token, token_expires_at, scope, connected_at)
          VALUES ('1', 'sebastian@vaerksted.ai', 'sample', 'sample', '\(expires)', 'sample', '\(connected)');
        """
        var db: OpaquePointer?
        guard sqlite3_open(url.path, &db) == SQLITE_OK else { throw DemoData.SeedError(description: "Could not open the database") }
        defer { sqlite3_close(db) }
        var message: UnsafeMutablePointer<CChar>?
        guard sqlite3_exec(db, sql, nil, nil, &message) == SQLITE_OK else {
            let text = message.map { String(cString: $0) } ?? "unknown error"
            sqlite3_free(message)
            throw DemoData.SeedError(description: text)
        }
    }
}
#endif
