import LocalAuthentication

/// Face ID or the device passcode, asked before a meeting marked sensitive (Settings > Professional use) is shown.
/// No Skjald account and nothing leaves the device: this is the phone's own check.
enum SensitiveLock {
    /// True when the meeting may be shown. A phone with no passcode set has nothing to ask with, so it is shown; any
    /// other failure (cancelled, wrong face and passcode, system cancel) keeps it covered.
    static func unlock(reason: String) async -> Bool {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            return (error as? LAError)?.code == .passcodeNotSet
        }
        do {
            return try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
        } catch {
            return false
        }
    }
}
