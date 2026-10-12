import Foundation

// The pure parts of push registration (Sources/Features/CloudUpload/PushLogic.swift).
// Run: scripts/test-push-logic.sh

var failures = 0
func check(_ condition: Bool, _ message: String, line: Int = #line) {
    if !condition {
        failures += 1
        print("FAIL (line \(line)): \(message)")
    }
}

@main
struct Tests {
    static func main() {
        // Token: lowercase hex, two digits per byte, leading zeros kept.
        check(PushLogic.hex(Data([0x00, 0x0a, 0xff, 0x10])) == "000aff10", "hex keeps leading zeros")
        check(PushLogic.hex(Data()) == "", "empty token")
        check(PushLogic.hex(Data(repeating: 0xAB, count: 32)).count == 64, "a 32-byte token is 64 hex digits")

        // Environment: from the provisioning profile's aps-environment.
        let dev = "junk\u{0}<dict><key>aps-environment</key>\n\t<string>development</string></dict>"
        let prod = "<key>aps-environment</key><string>production</string>"
        check(PushLogic.environment(profile: dev) == "development", "a development profile")
        check(PushLogic.environment(profile: prod) == "production", "a production profile")
        check(PushLogic.environment(profile: nil) == "production", "no profile is a store build")
        check(PushLogic.environment(profile: "no entitlement here") == "production", "no aps-environment key")
        check(PushLogic.environment(profile: "<key>aps-environment</key>") == "production", "a cut-off profile")
        check(PushLogic.environment(profile: "<key>aps-environment</key><string>weird</string>") == "production", "an unknown value")
        check(
            PushLogic.environment(profile: "<key>aps-environment</key>\n   <string>\n  development\n </string>") == "development",
            "whitespace around the value")

        // The job id in a push.
        check(PushLogic.jobId(in: ["jobId": "j-123", "aps": ["alert": ["title": "x"]]]) == "j-123", "job id")
        check(PushLogic.jobId(in: ["aps": [:]]) == nil, "no job id")
        check(PushLogic.jobId(in: ["jobId": ""]) == nil, "empty job id")
        check(PushLogic.jobId(in: ["jobId": 5]) == nil, "job id of the wrong type")

        if failures > 0 {
            print("\(failures) failure(s)")
            exit(1)
        }
        print("OK")
    }
}
