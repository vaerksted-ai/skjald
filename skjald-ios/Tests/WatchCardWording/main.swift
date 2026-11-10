import Foundation

// Checks what the Watch participant card says (Sources/Features/Recording/WatchCardWording.swift) on top of the
// wording rules in RecordingRules.swift. Run with scripts/test-recording-rules.sh.

var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String, line: Int = #line) {
    if actual != expected {
        failures += 1
        print("FAIL line \(line): \(what): got \(actual), expected \(expected)")
    }
}

let audioLine = "I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up."

// Waiting for the Cloud answer: no wording at all, so the old sentence never flashes.
expect(RecordingConsentWording.forWatchCard(region: "DK", cloud: nil, cloudAnswered: false), nil, "nothing before the answer (device)")
expect(RecordingConsentWording.forWatchCard(region: "DK", cloud: .audio, cloudAnswered: false), nil, "nothing before the answer (Cloud)")

// A Cloud meeting: the English Cloud line alone, the region sentence hidden, and the record keeps what was shown.
for region in ["DK", "DE", "FR", "SE"] {
    guard let cloud = RecordingConsentWording.forWatchCard(region: region, cloud: .audio, cloudAnswered: true) else {
        failures += 1
        print("FAIL \(region): no wording after the Cloud answer")
        continue
    }
    expect(cloud.text, "", "\(region) Cloud: the region sentence is hidden")
    expect(cloud.cloudLine, audioLine, "\(region) Cloud: the same English line as the phone")
    expect(cloud.announced, audioLine, "\(region) Cloud: the record keeps the line that was shown")
    // The language the card reports with that wording (WatchHost.report) is English, not the region's.
    expect(cloud.language, "en", "\(region) Cloud: the record's language is English")
    expect(cloud.announced.contains("stays on my machine") || cloud.announced.contains("bliver på min maskine"), false, "\(region) Cloud: never says it stays on the machine")
    expect(cloud, RecordingConsentWording.for(region: region, cloud: .audio), "\(region) Cloud: identical to the phone's wording")
}

// A device meeting reads exactly as today, and the record keeps today's text and the region's language.
let regionLanguage = ["DK": "da", "DE": "de", "FR": "fr", "SE": "en"]
for region in ["DK", "DE", "FR", "SE"] {
    guard let device = RecordingConsentWording.forWatchCard(region: region, cloud: nil, cloudAnswered: true) else {
        failures += 1
        print("FAIL \(region): no wording after the device answer")
        continue
    }
    expect(device, RecordingConsentWording.for(region: region), "\(region) device: today's wording")
    expect(device.cloudLine, nil, "\(region) device: no Cloud line")
    expect(device.announced, device.text, "\(region) device: the record keeps today's text")
    expect(device.language, regionLanguage[region] ?? "en", "\(region) device: the record's language is the region's")
}
expect(RecordingConsentWording.forWatchCard(region: "DK", cloud: nil, cloudAnswered: true)?.text, "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.", "DK device text unchanged")

if failures == 0 { print("watch card wording: all checks passed") } else { print("\(failures) FAILED"); exit(1) }
