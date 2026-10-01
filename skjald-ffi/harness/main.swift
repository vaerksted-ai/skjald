import Foundation

// Opens the database through the Rust core and prints the Home timeline.
// Driven by scripts/test-swift-ffi.sh; not part of any app.
let path = CommandLine.arguments[1]
do {
    let core = try await openCore(dbPath: path)
    let sessions = try await core.timeline()
    print("sessions: \(sessions.count)")
    for s in sessions {
        print("- \(s.id) | \(s.title) | start=\(s.startedAt) | duration=\(s.duration.map { String($0) } ?? "nil") | status=\(s.status ?? "none")")
    }
    if let first = sessions.first {
        let info = try await core.processingInfo(meetingId: first.id)
        print("processing: title=\(info.title) duration=\(info.duration) partial=\(info.partial) estimate=\(info.estimateSeconds)")
    }
    do {
        _ = try await core.processingInfo(meetingId: "does-not-exist")
        print("ERROR: expected a failure")
    } catch {
        print("unknown id -> \(error)")
    }
    // home: word search over transcript lines
    let hits = try await core.searchMoments(query: "BUDGET")
    print("search: \(hits.count)")
    for h in hits { print("hit \(h.meetingId) \(h.lineId) \(h.text)") }
    print("search empty: \(try await core.searchMoments(query: "  ").count)")
} catch {
    print("failed: \(error)")
    exit(1)
}
