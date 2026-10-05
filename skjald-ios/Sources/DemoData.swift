#if DEBUG
import Foundation
import SQLite3

/// Debug-only sample sessions, written straight into this app's own database so the list has
/// something to show. Release builds do not contain this.
enum DemoData {
    struct SeedError: Error, CustomStringConvertible {
        let description: String
    }

    static func seed(databaseAt url: URL, now: Date = Date()) throws {
        let iso = ISO8601DateFormatter()
        func time(_ minutesAgo: Double) -> String { iso.string(from: now.addingTimeInterval(-minutesAgo * 60)) }

        // (id, title, minutes ago it started, length in minutes, source)
        let rows: [(String, String, Double, Double, String)] = [
            ("demo-1", "Budget review", 95, 48, "recording"),
            ("demo-2", "Standup", 60 * 22, 15, "recording"),
            ("demo-3", "Customer call: Nordic Freight", 60 * 26, 52, "recording"),
            ("demo-4", "Voice memo", 60 * 50, 4, "import"),
            ("demo-5", "Watch recording", 60 * 24 * 3, 31, "watch"),
            ("demo-6", "Quarterly planning", 60 * 24 * 9, 74, "recording"),
        ]
        var sql = ""
        for (id, title, ago, length, source) in rows {
            let start = time(ago), end = time(ago - length)
            let escaped = title.replacingOccurrences(of: "'", with: "''")
            sql += "INSERT OR REPLACE INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source) "
                + "VALUES ('\(id)','\(escaped)','\(start)','\(end)','\(start)','\(end)','\(source)');\n"
        }
        try run(sql, at: url)
    }

    static func clear(databaseAt url: URL) throws {
        try run("DELETE FROM meetings;", at: url)
    }

    private static func run(_ sql: String, at url: URL) throws {
        var db: OpaquePointer?
        guard sqlite3_open(url.path, &db) == SQLITE_OK else {
            throw SeedError(description: "Could not open the database")
        }
        defer { sqlite3_close(db) }
        var message: UnsafeMutablePointer<CChar>?
        guard sqlite3_exec(db, sql, nil, nil, &message) == SQLITE_OK else {
            let text = message.map { String(cString: $0) } ?? "unknown error"
            sqlite3_free(message)
            throw SeedError(description: text)
        }
    }
}
#endif
