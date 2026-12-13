import Foundation

// The Send surface's rows and wording. A literal port of frontend/src/components/session/shareState.ts
// (design handoff v5, "Send popover"), kept free of UIKit/SwiftUI so it can be tested on its own with
// scripts/test-share-logic.sh. One tap on a row sends; the result is a toast, not a state on the row.

/// What the rows need to know about a destination. The generated `ShareDestination` conforms (ShareSheetScreen.swift);
/// the logic test supplies its own.
protocol DestinationInfo {
    var id: String { get }
    var name: String { get }
    var url: String { get }
    var enabled: Bool { get }
    /// True while the destination's last send failed. Stays true until a send gets through.
    var sendFailed: Bool { get }
}

extension DestinationInfo {
    var sendFailed: Bool { false }
}

enum SendKind: Equatable {
    case mail, pdf, docx, copy, destination
}

/// One line in the sheet. A destination row carries the destination it sends to.
struct SendRow: Identifiable, Equatable {
    let key: String
    let kind: SendKind
    let label: String
    /// The mono note at the row's right edge.
    let sub: String
    /// The destination's id, for a destination row.
    let destinationId: String?

    var id: String { key }
}

enum ShareRows {
    /// How long the toast stays (README: 2.2 s).
    static let toastSeconds: Double = 2.2
    /// A problem needs longer to read than a confirmation. (The row in the Send sheet keeps showing it after this.)
    static let problemToastSeconds: Double = 6
    /// How long a send to a destination waits, with an Undo on the toast, before the request goes out.
    static let undoSeconds: Double = 5
    /// The toast after Undo: nothing was sent.
    static let undoneToast = "Not sent"
    /// The add row's label. Notion and Slack are not integrations of ours; they are webhooks the person
    /// names, so the row says what it adds.
    static let addDestinationLabel = "Add a destination"
    /// The toast after Mail: a draft was opened, nothing was sent.
    static let mailToast = "Opened in Mail"
    /// The toast after Copy.
    static let copyToast = "Copied"
    /// The toast after a file export. On iOS the files go to the share sheet, so the web's
    /// `exportToast(0)` ("Shared") is the one that applies.
    static let sharedToast = "Shared as PDF"
    /// The toast after Word.
    static let wordToast = "Shared as Word"

    /// Notion and Slack are not integrations of ours: they are webhooks the person named so. Matched by name.
    private static let knownDestinations = ["notion", "slack"]

    private static func knownRank(_ d: some DestinationInfo) -> Int {
        let name = d.name.lowercased()
        return knownDestinations.firstIndex(where: { name.contains($0) }) ?? knownDestinations.count
    }

    /// `new URL(url).host`: the host, with the port only when it is not the scheme's default. The input
    /// itself when it does not parse as an absolute URL (the web falls back to it the same way).
    static func hostOf(_ url: String) -> String {
        guard let parsed = URL(string: url), let host = parsed.host, !host.isEmpty, parsed.scheme != nil else { return url }
        guard let port = parsed.port else { return host }
        let isDefault = (parsed.scheme == "https" && port == 443) || (parsed.scheme == "http" && port == 80)
        return isDefault ? host : "\(host):\(port)"
    }

    /// A destination row: its name, with "webhook" as the note (the prototype's).
    /// The row's note while the destination's last send failed. It stays until a send gets through, unlike the toast.
    static let failedNote = "last send failed"

    static func destinationRow(_ d: some DestinationInfo) -> SendRow {
        SendRow(key: "destination:\(d.id)", kind: .destination, label: d.name,
                sub: d.sendFailed ? failedNote : "webhook", destinationId: d.id)
    }

    /// The rows, in the prototype's order: Mail, the destinations (Notion and Slack first when
    /// the person has webhooks by those names), PDF, Word, Copy. Disabled destinations are left out.
    static func sendRows<D: DestinationInfo>(_ destinations: [D], hasConsent: Bool) -> [SendRow] {
        // Stable: ties keep the list's own (oldest-first) order.
        let enabled = destinations
            .filter(\.enabled)
            .enumerated()
            .sorted { a, b in
                let (ra, rb) = (knownRank(a.element), knownRank(b.element))
                return ra != rb ? ra < rb : a.offset < b.offset
            }
            .map { destinationRow($0.element) }
        return [SendRow(key: "mail", kind: .mail, label: "Mail", sub: "recap", destinationId: nil)]
            + enabled
            + [
                SendRow(key: "pdf", kind: .pdf, label: "PDF", sub: hasConsent ? "consent record" : "", destinationId: nil),
                SendRow(key: "docx", kind: .docx, label: "Word", sub: "", destinationId: nil),
                SendRow(key: "copy", kind: .copy, label: "Copy", sub: "text", destinationId: nil),
            ]
    }

    /// Whether a send of this kind waits `undoSeconds` for an Undo first. Only the webhook destinations do:
    /// they leave the device. Mail, PDF, Word and Copy open something the person then confirms themselves.
    static func defersSend(_ kind: SendKind) -> Bool {
        kind == .destination
    }

    /// The Undo toast while a destination's send is held back.
    static func holdingMessage(_ row: SendRow) -> String {
        "Sending to \(row.label)"
    }

    /// The line while a destination's first attempt is running.
    static func sendingMessage(_ row: SendRow) -> String {
        "Sending to \(row.label)"
    }

    /// The toast after a webhook's first attempt: delivered, or not yet (the app keeps trying for 24 h).
    static func deliveryMessage(status: String, name: String) -> (ok: Bool, text: String) {
        status == "success"
            ? (true, "Sent to \(name)")
            : (false, "\(name) did not get it yet. I will keep trying.")
    }
}
