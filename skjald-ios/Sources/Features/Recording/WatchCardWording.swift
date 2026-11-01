import Foundation

extension RecordingConsentWording {
    /// What the Watch participant card says, and so what the consent record keeps for the watch recording
    /// (`announced`). nil until the Cloud answer is in (`cloudAnswered`), so the region sentence ("stays on my
    /// machine") never shows first for a meeting that goes to Skjald Cloud. `cloud` is nil for a device meeting,
    /// which reads exactly as before.
    static func forWatchCard(region: String, cloud: CloudSend?, cloudAnswered: Bool) -> RecordingConsentWording? {
        cloudAnswered ? .for(region: region, cloud: cloud) : nil
    }
}
