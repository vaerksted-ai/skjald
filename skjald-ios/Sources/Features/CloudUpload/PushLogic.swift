import Foundation

/// The pure parts of push registration, so they run on the Mac without the app or a device
/// (`scripts/test-push-logic.sh`).
enum PushLogic {
    /// An APNs device token as the lowercase hex string the service stores.
    static func hex(_ token: Data) -> String {
        token.map { String(format: "%02x", $0) }.joined()
    }

    /// The APNs environment this build was signed for.
    ///
    /// A build signed with a development profile (Xcode, `devicectl` installs) carries
    /// `embedded.mobileprovision`, whose `aps-environment` says `development`. TestFlight and App Store
    /// builds are re-signed by Apple and carry no profile; they use the production APNs. An unreadable
    /// profile also means production: sending a store build's token to the sandbox would silently never
    /// arrive, and the reverse fails loudly with BadDeviceToken.
    ///
    /// - Parameter profile: the profile file's contents as text (a CMS blob whose property list is in
    ///   the clear), or nil when the file is absent.
    static func environment(profile: String?) -> String {
        guard let profile, let key = profile.range(of: "<key>aps-environment</key>") else { return "production" }
        let rest = profile[key.upperBound...]
        guard let open = rest.range(of: "<string>"),
            let close = rest.range(of: "</string>", range: open.upperBound..<rest.endIndex)
        else { return "production" }
        let value = rest[open.upperBound..<close.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
        return value == "development" ? "development" : "production"
    }

    /// The one field a push carries that the app uses: which job finished.
    static func jobId(in userInfo: [AnyHashable: Any]) -> String? {
        guard let id = userInfo["jobId"] as? String, !id.isEmpty else { return nil }
        return id
    }
}
