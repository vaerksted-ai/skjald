import Foundation

/// A design-partner (TestFlight) build carries the hviske model inside the app (`project.yml`, "Bundle hviske"). The core links
/// it as the model on the device, without copying it, so Danish speech recognition is there from the first launch with no
/// download and no sign-in. A public build carries nothing and `isInBuild` is false.
enum BundledHviske {
    /// The model folder inside the app bundle, if this build has one.
    static var bundlePath: String? { Bundle.main.path(forResource: "hviske-v5-tiny", ofType: nil) }

    static var isInBuild: Bool { bundlePath != nil }

    /// Makes the bundled model the one on the device. At every launch: the bundle's path changes when the app is updated.
    static func link(core: SkjaldCore) {
        guard let path = bundlePath else { return }
        do {
            let changed = try core.enginesUseBundledHviske(bundlePath: path)
            if changed { diagNote(category: "engine", message: "hviske: the model in the app is now the model on the device") }
        } catch {
            diagNote(category: "engine", message: "hviske: the model in the app could not be used: \(error)")
        }
    }
}
