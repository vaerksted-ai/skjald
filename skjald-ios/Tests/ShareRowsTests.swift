import Foundation

// Mirrors the cases of frontend/src/components/session/shareState.ts. Run: scripts/test-share-logic.sh

struct Dest: DestinationInfo {
    let id: String
    let name: String
    let url: String
    var enabled = true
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
        check(rows.map(\.sub) == ["recap", "hooks.maskin.ai", "", "", "text"], "subs \(rows.map(\.sub))")
        check(rows[1].destinationId == "1", "destination id")
        check(rows[0].destinationId == nil, "mail has no destination")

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

        // "Add a destination" is offered until a Notion or Slack webhook exists.
        check(ShareRows.offersAddDestination([Dest]()), "offer with none")
        check(ShareRows.offersAddDestination([crm]), "offer with only custom")
        check(!ShareRows.offersAddDestination([crm, slack]), "no offer with slack")
        check(ShareRows.offersAddDestination([Dest(id: "s", name: "Slack", url: "https://s.test", enabled: false)]), "disabled slack does not count")

        // Host: port only when it is not the default; unparsable input comes back as it was.
        check(ShareRows.hostOf("https://hooks.pipedrive.com/v1/a/b") == "hooks.pipedrive.com", "host")
        check(ShareRows.hostOf("http://127.0.0.1:8080/webhook") == "127.0.0.1:8080", "host with port")
        check(ShareRows.hostOf("https://x.test:443/h") == "x.test", "default port dropped")
        check(ShareRows.hostOf("not a url") == "not a url", "unparsable")

        // Wording.
        check(ShareRows.sendingMessage(rows[1]) == "Sending to Maskin…", "sending")
        let sent = ShareRows.deliveryMessage(status: "success", name: "Maskin")
        check(sent.ok && sent.text == "Sent to Maskin", "sent")
        let late = ShareRows.deliveryMessage(status: "pending", name: "Maskin")
        check(!late.ok && late.text == "Maskin did not get it yet. I will keep trying.", "not yet")
        check(ShareRows.deliveryMessage(status: "failed", name: "A").ok == false, "failed is a problem")
        check(ShareRows.mailToast == "Opened in Mail" && ShareRows.copyToast == "Copied" && ShareRows.sharedToast == "Shared", "toasts")
        check(ShareRows.toastSeconds == 2.2, "toast duration")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
