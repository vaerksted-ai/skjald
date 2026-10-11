import Foundation

/// Registers the downloader with the core and recreates the session. Once, from `App.init`.
enum ModelDownloadWiring {
    static func install() {
        BackgroundModelDownloader.shared.resume()
        // The Wi-Fi-only switch lives in the core; until it is read the downloader assumes it is on.
        Task {
            if let core = try? await SettingsModel.shared.core() {
                BackgroundModelDownloader.shared.wifiOnly = core.modelsWifiOnly()
            }
        }
        modelSetFileDownloader(downloader: BackgroundModelDownloader.shared)
    }
}
