import SwiftUI

/// The Danish model's download for a design partner (`SkjaldCore.enginesHviskeDownload`): its progress, whether
/// it is running, and what to tell the person when it ends. The weights come from the Skjald Cloud service, to
/// signed-in accounts on its allow list; the pure parts are `HviskeDownloadLogic`.
@MainActor
final class HviskeDownloadModel: ObservableObject {
    @Published private(set) var percent = 0
    @Published private(set) var downloading = false
    /// Why the last download did not finish, in words; nil after a success or a cancel.
    @Published private(set) var message: String?

    /// Follows the core's progress events until the view goes away (use from `.task`).
    func listen() async {
        for await event in CoreEvents.shared.stream() {
            if event.name == "model-download-progress", let p = HviskeDownloadLogic.percent(json: event.payloadJSON) { percent = p }
        }
    }

    /// Runs the download and then `onFinished` (the page reloads what is on the device).
    func start(core: SkjaldCore, onFinished: @escaping () async -> Void) async {
        guard !downloading else { return }
        downloading = true
        percent = 0
        message = nil
        let result = await core.enginesHviskeDownload()
        downloading = false
        message = HviskeDownloadLogic.message(code: result.code, text: result.message)
        await onFinished()
    }

    func cancel(core: SkjaldCore) {
        core.enginesHviskeCancelDownload()
    }
}
