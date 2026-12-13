import Foundation

// Mirrors the cases of frontend/src/components/session/shareState.ts. Run: scripts/test-share-logic.sh

struct Dest: DestinationInfo {
    let id: String
    let name: String
    let url: String
    var enabled = true
    var sendFailed = false
}

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}

@main
struct Tests {
    static func main() {
        // Order: Mail, destinations, PDF, Word, Copy.
        let maskin = Dest(id: "1", name: "Maskin", url: "https://hooks.maskin.ai/v1/x/skjald")
        let rows = ShareRows.sendRows([maskin], hasConsent: false)
        check(rows.map(\.key) == ["mail", "destination:1", "pdf", "docx", "copy"], "row order \(rows.map(\.key))")
        check(rows.map(\.label) == ["Mail", "Maskin", "PDF", "Word", "Copy"], "labels")
        check(rows.map(\.sub) == ["recap", "webhook", "", "", "text"], "subs \(rows.map(\.sub))")
        check(rows[1].destinationId == "1", "destination id")
        check(rows[0].destinationId == nil, "mail has no destination")

        // A destination whose last send failed says so on its row, until a send gets through.
        let broken = Dest(id: "9", name: "Maskin", url: "https://hooks.maskin.ai/v1/x/skjald", sendFailed: true)
        check(ShareRows.sendRows([broken], hasConsent: false)[1].sub == ShareRows.failedNote, "failed note on the row")
        check(ShareRows.sendRows([maskin], hasConsent: false)[1].sub == "webhook", "no note when the last send worked")

        // The PDF row names the consent record when the session has one.
        check(ShareRows.sendRows([Dest](), hasConsent: true)[1].sub == "consent record", "consent note")

        // Disabled destinations are left out.
        let off = Dest(id: "2", name: "Off", url: "https://x.test/h", enabled: false)
        check(ShareRows.sendRows([maskin, off], hasConsent: false).count == 5, "disabled left out")

        // Notion and Slack first (in that order), matched by name; others keep their order.
        let crm = Dest(id: "a", name: "CRM webhook", url: "https://crm.test/h")
        let slack = Dest(id: "b", name: "Team Slack", url: "https://slack.test/h")
        let notion = Dest(id: "c", name: "notion pages", url: "https://notion.test/h")
        let other = Dest(id: "d", name: "Zapier", url: "https://zap.test/h")
        let ordered = ShareRows.sendRows([crm, slack, other, notion], hasConsent: false)
            .filter { $0.kind == .destination }.map(\.label)
        check(ordered == ["notion pages", "Team Slack", "CRM webhook", "Zapier"], "known first \(ordered)")

        // The add row is always there and says what it adds; it no longer depends on the destinations.
        check(ShareRows.addDestinationLabel == "Add a destination", "add row label")

        // Only a webhook destination waits for Undo; Mail, PDF, Word and Copy are immediate.
        check(ShareRows.defersSend(.destination), "destination defers")
        check(![SendKind.mail, .pdf, .docx, .copy].contains(where: ShareRows.defersSend), "others are immediate")
        check(rows.filter { ShareRows.defersSend($0.kind) }.map(\.key) == ["destination:1"], "one deferred row")
        check(ShareRows.holdingMessage(rows[1]) == "Sending to Maskin", "holding message")
        check(ShareRows.undoneToast == "Not sent", "undone toast")

        // Host: port only when it is not the default; unparsable input comes back as it was.
        check(ShareRows.hostOf("https://hooks.pipedrive.com/v1/a/b") == "hooks.pipedrive.com", "host")
        check(ShareRows.hostOf("http://127.0.0.1:8080/webhook") == "127.0.0.1:8080", "host with port")
        check(ShareRows.hostOf("https://x.test:443/h") == "x.test", "default port dropped")
        check(ShareRows.hostOf("not a url") == "not a url", "unparsable")

        // Wording.
        check(ShareRows.sendingMessage(rows[1]) == "Sending to Maskin", "sending")
        let sent = ShareRows.deliveryMessage(status: "success", name: "Maskin")
        check(sent.ok && sent.text == "Sent to Maskin", "sent")
        let late = ShareRows.deliveryMessage(status: "pending", name: "Maskin")
        check(!late.ok && late.text == "Maskin did not get it yet. I will keep trying.", "not yet")
        check(ShareRows.deliveryMessage(status: "failed", name: "A").ok == false, "failed is a problem")
        check(ShareRows.mailToast == "Opened in Mail" && ShareRows.copyToast == "Copied" && ShareRows.sharedToast == "Shared as PDF" && ShareRows.wordToast == "Shared as Word", "toasts")
        check(ShareRows.toastSeconds == 2.2, "toast duration")
        check(ShareRows.undoSeconds == 5, "undo window")
        check(ShareRows.undoSeconds > ShareRows.toastSeconds, "undo outlasts the plain toast")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
