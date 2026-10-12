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
            ("demo-7", "Partner call: Nordea", 60 * 24 * 2, 74, "recording"),
            ("demo-8", "Hallway chat", 60 * 24 * 4, 6, "recording"),
            ("demo-9", "Planning for the second half of the year with the whole product and design leadership team", 60 * 24 * 6, 62, "recording"),
            ("demo-10", "Old standup (before processed-on was recorded)", 60 * 24 * 40, 14, "recording"),
        ]
        var sql = ""
        for (id, title, ago, length, source) in rows {
            let start = time(ago), end = time(ago - length)
            let escaped = title.replacingOccurrences(of: "'", with: "''")
            sql += "INSERT OR REPLACE INTO meetings (id,title,created_at,updated_at,started_at,ended_at,source) "
                + "VALUES ('\(id)','\(escaped)','\(start)','\(end)','\(start)','\(end)','\(source)');\n"
        }
        sql += rowStates(now: now)
        try run(sql, at: url)
    }

    /// One session in each state the Home row can show (`-skjaldSeed`): WRITE-UP READY (demo-1, demo-5 from
    /// the Watch), WRITING (demo-2), UNFINISHED (demo-3), IMPORTED (demo-4), SENT TO NOTION (demo-6), CLOUD
    /// (demo-7), no state at all (demo-8), a two-line title (demo-9) and a meeting from
    /// before `processed_on` existed (demo-10: no origin segment).
    private static func rowStates(now: Date) -> String {
        let iso = ISO8601DateFormatter()
        let stamp = iso.string(from: now)
        func completed(_ id: String) -> String {
            "INSERT OR REPLACE INTO summary_processes (meeting_id,status,created_at,updated_at,result) "
            + "VALUES ('\(id)','completed','\(stamp)','\(stamp)','{\"markdown\":\"**Summary**\\n\\nA short write-up.\"}');\n"
        }
        var sql = ""
        // demo-1's outcome is written by SessionDemoData; the rest get a stored one here.
        for id in ["demo-4", "demo-5", "demo-6", "demo-7", "demo-9", "demo-10"] { sql += completed(id) }
        sql += "INSERT OR REPLACE INTO summary_processes (meeting_id,status,created_at,updated_at,result) VALUES ('demo-2','PENDING','\(stamp)','\(stamp)',NULL);\n"
        sql += "INSERT OR REPLACE INTO summary_processes (meeting_id,status,created_at,updated_at,error) VALUES ('demo-3','failed','\(stamp)','\(stamp)','The model stopped early');\n"
        for id in ["demo-1", "demo-4", "demo-5", "demo-6", "demo-9"] { sql += "UPDATE meetings SET processed_on='device' WHERE id='\(id)';\n" }
        sql += "UPDATE meetings SET processed_on='cloud' WHERE id='demo-7';\n"
        // demo-6 was sent to Notion: a destination and one successful delivery.
        sql += "INSERT OR REPLACE INTO webhooks (id,url,secret,event_types,name,created_at,updated_at) "
            + "VALUES ('demo-hook','https://example.test/notion','demo','[\"outcome.created\"]','Notion','\(stamp)','\(stamp)');\n"
        sql += "INSERT OR REPLACE INTO webhook_deliveries (id,webhook_id,event_type,payload,status,created_at,updated_at,delivered_at,meeting_id) "
            + "VALUES ('demo-delivery','demo-hook','outcome.created','{}','success','\(stamp)','\(stamp)','\(stamp)','demo-6');\n"
        return sql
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
