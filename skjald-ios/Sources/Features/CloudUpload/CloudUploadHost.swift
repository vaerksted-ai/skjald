import SwiftUI
import UIKit

/// Receives the system's relaunch for a finished background upload
/// (`application(_:handleEventsForBackgroundURLSession:completionHandler:)`); SwiftUI has no scene
/// callback for it. Attached with `@UIApplicationDelegateAdaptor` in `SkjaldApp`.
final class SkjaldAppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        handleEventsForBackgroundURLSession identifier: String,
        completionHandler: @escaping () -> Void
    ) {
        NativeCloudUploader.shared.handleEvents(identifier: identifier, completionHandler: completionHandler)
    }
}

/// Gives the core its uploader and the background poll its task. Once, from `App.init`, before the app
/// finishes launching: BGTaskScheduler needs the registration there, and a relaunch for a finished
/// transfer needs the session recreated before its callbacks arrive.
enum CloudUploadWiring {
    static func install() {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        cloudSetClientVersion(version: version)
        NativeCloudUploader.shared.resume()
        cloudSetUploader(uploader: NativeCloudUploader.shared)
        CloudBackgroundPoll.register()
    }
}
