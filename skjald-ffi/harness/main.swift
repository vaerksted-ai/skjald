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
    // Sharing: destinations, copy text, files, email draft.
    print("share destinations: \(try await core.shareListDestinations().count)")
    if let first = sessions.first {
        let copy = try await core.shareCopyText(meetingId: first.id, done: [])
        print("share copy: \(copy.components(separatedBy: "\n").first ?? "")")
        let files = try await core.shareExportFiles(
            meetingId: first.id, format: "md",
            include: ShareExportOptions(outcome: true, transcript: true, speakers: true, recording: false))
        let text = try String(contentsOfFile: files[0], encoding: .utf8)
        print("share md: \(files.count) file, starts=\(text.components(separatedBy: "\n").first ?? "")")
        let pdf = try await core.shareExportFiles(
            meetingId: first.id, format: "pdf",
            include: ShareExportOptions(outcome: true, transcript: true, speakers: true, recording: false))
        print("share pdf: \(try Data(contentsOf: URL(fileURLWithPath: pdf[0])).prefix(8).map { String(UnicodeScalar($0)) }.joined())")
        let draft = try await core.shareEmailDraft(meetingId: first.id)
        print("share email: subject=\(draft.subject) mailto=\(draft.mailto.hasPrefix("mailto:?subject="))")
    }
    do {
        _ = try await core.processingInfo(meetingId: "does-not-exist")
        print("ERROR: expected a failure")
    } catch {
        print("unknown id -> \(error)")
    }
    // home: word search over transcript lines
    let hits = try await core.searchMoments(query: "BUDGET", tag: nil, from: nil, to: nil)
    print("search: \(hits.count)")
    for h in hits { print("hit \(h.meetingId) \(h.lineId) \(h.text)") }
    print("search empty: \(try await core.searchMoments(query: "  ", tag: nil, from: nil, to: nil).count)")
} catch {
    print("failed: \(error)")
    exit(1)
}
