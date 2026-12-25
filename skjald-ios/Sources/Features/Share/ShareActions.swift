import MessageUI
import SwiftUI
import UIKit

/// Gives the sharing code the Rust core. The screen supplies it from the app's store.
typealias ShareCoreProvider = () async throws -> SkjaldCore

/// What each row does (frontend/src/components/session/useShare.ts `sendRow`). Every path ends in a
/// toast: the sheet has closed by the time a webhook answers, so this is not tied to any view.
///
/// A send to a destination is held back for `ShareRows.undoSeconds` with an Undo on the toast. The held
/// send lives here, not in the sheet, so closing the sheet does not drop it. It goes out when the time
/// is up, at once if the app leaves the foreground, and at once if another send is started.
@MainActor
final class ShareActions {
    static let shared = ShareActions()

    /// A destination send waiting for its Undo window to pass.
    private struct Held {
        let row: SendRow
        let meetingId: String
        let core: ShareCoreProvider
    }

    private var held: Held?
    private var backgroundObserver: NSObjectProtocol?

    init() {
        backgroundObserver = NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
        ) { [weak self] _ in
            Task { @MainActor in self?.releaseHeld() }
        }
    }

    /// Everything but the recording travels in a file export (the web's `saveFile`).
    private let includeAll = ShareExportOptions(outcome: true, transcript: true, speakers: true, recording: false)

    /// Starts sending `row` and returns at once; the answer arrives as a toast.
    func press(_ row: SendRow, meetingId: String, core: @escaping ShareCoreProvider) {
        if ShareRows.defersSend(row.kind), row.destinationId != nil {
            hold(Held(row: row, meetingId: meetingId, core: core))
        } else {
            Task { await send(row, meetingId: meetingId, core: core) }
        }
    }

    /// Shows the Undo toast and sends when it runs out.
    private func hold(_ send: Held) {
        // One held send at a time: starting another sends the first now.
        releaseHeld(announce: false)
        ShareToastCenter.shared.showUndo(
            ShareRows.holdingMessage(send.row),
            onUndo: { [weak self] in
                self?.held = nil
                ShareToastCenter.shared.show(ShareRows.undoneToast)
            },
            onExpire: { [weak self] replaced in self?.releaseHeld(announce: !replaced) }
        )
        // After the toast: it settles an earlier Undo toast on the way, which must not find this send.
        held = send
    }

    /// Sends the held send now, if there is one. With `announce` the toast says it is sending; without,
    /// the toast on screen is left alone (another one has just taken its place).
    func releaseHeld(announce: Bool = true) {
        guard let pending = held else { return }
        held = nil
        if announce { ShareToastCenter.shared.show(ShareRows.sendingMessage(pending.row), .pending) }
        // The request may need a moment after the app has left the foreground.
        let app = UIApplication.shared
        var background = UIBackgroundTaskIdentifier.invalid
        background = app.beginBackgroundTask(withName: "skjald.share.send") {
            app.endBackgroundTask(background)
            background = .invalid
        }
        Task {
            await send(pending.row, meetingId: pending.meetingId, core: pending.core)
            if background != .invalid { app.endBackgroundTask(background) }
        }
    }

    func send(_ row: SendRow, meetingId: String, core: ShareCoreProvider) async {
        let toast = ShareToastCenter.shared
        do {
            let handle = try await core()
            switch row.kind {
            case .mail:
                let draft = try await handle.shareEmailDraft(meetingId: meetingId)
                await ShareMail.present(draft)
                toast.show(ShareRows.mailToast)
            case .pdf, .docx:
                let format = row.kind == .pdf ? "pdf" : "docx"
                let files = try await handle.shareExportFiles(meetingId: meetingId, format: format, include: includeAll)
                await ShareFiles.present(files.map { URL(fileURLWithPath: $0) })
                toast.show(row.kind == .pdf ? ShareRows.sharedToast : ShareRows.wordToast)
            case .copy:
                // The ticks come from the core, so Copy says what the Outcome tab shows.
                let text = try await handle.shareCopyText(meetingId: meetingId)
                UIPasteboard.general.string = text
                toast.show(ShareRows.copyToast)
            case .destination:
                guard let webhookId = row.destinationId else { return }
                // A held send can outlive the sheet, so the plan is checked again where the request goes out.
                guard await CloudAccess.hasPlan(core: handle) else {
                    toast.show(PlanCopy.gateSendNotice(), .problem)
                    return
                }
                toast.show(ShareRows.sendingMessage(row), .pending)
                let delivery = try await handle.shareSendOutcome(
                    meetingId: meetingId, webhookId: webhookId, appVersion: Self.appVersion)
                let result = ShareRows.deliveryMessage(status: delivery.status, name: row.label)
                toast.show(result.text, result.ok ? .ok : .problem)
                UINotificationFeedbackGenerator().notificationOccurred(result.ok ? .success : .warning)
            }
        } catch {
            // The core's text is engine text: the toast says the cause, Settings > Diagnostics keeps the words.
            let raw = Self.message(of: error)
            diagNote(category: "share", message: "sending to \(row.label) failed: \(raw)")
            toast.show("\(row.label): \(FailureText.clause(raw))", .problem)
        }
    }

    /// The core's error text, not the enum's description.
    static func message(of error: Error) -> String {
        if let failure = error as? SkjaldError, case .Failed(let message) = failure { return message }
        return error.localizedDescription
    }

    private static var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }
}

// MARK: - System surfaces

/// The view controller to present from: the topmost one, once any sheet that is still closing has finished.
@MainActor
enum ShareTopController {
    static func find() async -> UIViewController? {
        // The Send sheet dismisses as the row is pressed; UIKit refuses to present over it until it is gone.
        for _ in 0..<30 {
            if let top = topmost(), !top.isBeingDismissed, !top.isBeingPresented, top.transitionCoordinator == nil {
                return top
            }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        return topmost()
    }

    private static func topmost() -> UIViewController? {
        let scene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive } ?? UIApplication.shared.connectedScenes.first as? UIWindowScene
        var top = scene?.windows.first(where: \.isKeyWindow)?.rootViewController ?? scene?.windows.first?.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }
}

/// Save to Files, AirDrop, Mail and the rest: the system share sheet for exported files.
@MainActor
enum ShareFiles {
    static func present(_ files: [URL]) async {
        guard !files.isEmpty, let top = await ShareTopController.find() else { return }
        let controller = UIActivityViewController(activityItems: files, applicationActivities: nil)
        // iPad presents it as a popover and needs somewhere to point.
        if let popover = controller.popoverPresentationController {
            popover.sourceView = top.view
            popover.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 0, height: 0)
            popover.permittedArrowDirections = []
        }
        top.present(controller, animated: true)
    }
}

/// The email recap: Apple's composer when Mail is set up, otherwise the `mailto:` link (which opens
/// whichever mail app the person uses; that is what the web does).
@MainActor
enum ShareMail {
    static func present(_ draft: ShareEmailDraft) async {
        if MFMailComposeViewController.canSendMail(), let top = await ShareTopController.find() {
            let composer = MFMailComposeViewController()
            composer.setSubject(draft.subject)
            composer.setMessageBody(draft.body, isHTML: false)
            let delegate = ComposerDelegate()
            composer.mailComposeDelegate = delegate
            // The composer holds its delegate weakly; keep it alive for as long as the composer shows.
            objc_setAssociatedObject(composer, &ComposerDelegate.key, delegate, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            top.present(composer, animated: true)
        } else if let url = URL(string: draft.mailto) {
            await UIApplication.shared.open(url)
        }
    }

    private final class ComposerDelegate: NSObject, MFMailComposeViewControllerDelegate {
        static var key = 0

        nonisolated func mailComposeController(
            _ controller: MFMailComposeViewController, didFinishWith result: MFMailComposeResult, error: Error?
        ) {
            DispatchQueue.main.async { controller.dismiss(animated: true) }
        }
    }
}
