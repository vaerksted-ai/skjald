#if DEBUG
import Foundation
import SQLite3

/// Debug-only: gives the first sample session (`demo-1`, from DemoData) a transcript, an outcome,
/// notes and a calendar invite, so the Session screen has something to show. Release builds do not
/// contain this.
enum SessionDemoData {
    static func seed(databaseAt url: URL) throws {
        let sql = """
        INSERT OR IGNORE INTO speakers (id,display_name,created_at,updated_at) VALUES
          ('demo-sp1','Speaker 1',datetime('now'),datetime('now')),
          ('demo-sp2','Speaker 2',datetime('now'),datetime('now'));
        DELETE FROM transcripts WHERE meeting_id='demo-1';
        INSERT INTO transcripts (id,meeting_id,transcript,timestamp,speaker_id,audio_start_time,audio_end_time,confidence,uncertain_word,uncertain_start,uncertain_end) VALUES
          ('demo-l0','demo-1','Welcome everyone. Let us start with the Q3 numbers.',datetime('now'),'speaker-me',0,6,0.96,NULL,NULL,NULL),
          ('demo-l1','demo-1','I talked to Bergman about the price band last week.',datetime('now'),'demo-sp1',7,12,0.31,'Bergman',16,23),
          ('demo-l2','demo-1','Then we move the launch to September and cut the scope.',datetime('now'),'demo-sp1',13,19,0.9,NULL,NULL,NULL),
          ('demo-l3','demo-1','Agreed. I will re-cut the QA plan by Friday.',datetime('now'),'demo-sp2',20,25,0.88,NULL,NULL,NULL);
        INSERT OR REPLACE INTO summary_processes (meeting_id,status,created_at,updated_at,result) VALUES
          ('demo-1','completed',datetime('now'),datetime('now'),
           '{"markdown":"**Summary**\\n\\nScope for Q3 was cut to two things and the launch moves to September.\\n\\n**Key Decisions**\\n\\n- [00:13] Launch date moves to 12 September.\\n- Danish onboarding ships first.\\n\\n**Action Items**\\n\\n1. Re-cut the QA plan - Owner: Mette, Due: Friday\\n2. Ask Bergman for the price band"}');
        INSERT OR REPLACE INTO meeting_typed_notes (id,meeting_id,t,text,created_at) VALUES
          ('demo-n1','demo-1',65,'Ask about the budget',datetime('now'));
        UPDATE meetings SET calendar_event_id='demo-evt', calendar_source='apple', calendar_attendees='["Mette Hansen"]' WHERE id='demo-1';
        INSERT OR REPLACE INTO meeting_markers (id,meeting_id,t,created_at) VALUES ('demo-m1','demo-1',33,datetime('now'));
        INSERT OR REPLACE INTO meeting_gaps (id,meeting_id,t,duration,reason,created_at) VALUES ('demo-g1','demo-1',26,100,'call',datetime('now'));
        INSERT OR REPLACE INTO meeting_consent (meeting_id,announced_at,region,language,wording,created_at) VALUES ('demo-1',datetime('now'),'DK','en','Announced',datetime('now'));
        """
        var db: OpaquePointer?
        guard sqlite3_open(url.path, &db) == SQLITE_OK else { return }
        defer { sqlite3_close(db) }
        var message: UnsafeMutablePointer<CChar>?
        if sqlite3_exec(db, sql, nil, nil, &message) != SQLITE_OK { sqlite3_free(message) }
    }
}
#endif

import SwiftUI

#if DEBUG
/// Debug-only launch options for the Session screen: `-skjaldTab transcript|notes` and
/// `-skjaldSessionSheet tag|reprocess|delete|rename` open that tab or sheet once the session has loaded.
private struct SessionDebugState: ViewModifier {
    @ObservedObject var model: SessionModel

    private func value(_ flag: String) -> String? {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: flag), args.indices.contains(i + 1) else { return nil }
        return args[i + 1]
    }

    func body(content: Content) -> some View {
        content.task {
            guard value("-skjaldTab") != nil || value("-skjaldSessionSheet") != nil else { return }
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            if let t = value("-skjaldTab"), let tab = SessionTab(rawValue: t) { model.changeTab(tab) }
            switch value("-skjaldSessionSheet") {
            case "tag": model.tagOpen = true
            case "reprocess": model.reprocessOpen = true
            case "delete": model.deleteAsked = true
            case "rename": model.renaming = true
            default: break
            }
        }
    }
}

extension View {
    func sessionDebugState(_ model: SessionModel) -> some View { modifier(SessionDebugState(model: model)) }
}
#else
extension View {
    func sessionDebugState(_ model: SessionModel) -> some View { self }
}
#endif
