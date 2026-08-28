import XCTest
@testable import skjald

// Round-trips SessionRecordingAttributes + its ContentState through
// JSONEncoder/Decoder to guard the ActivityKit payload contract (T9
// acceptance #6). If either the attributes struct or the content-state
// drifts, this test fails before the Live Activity renders an empty
// payload on device.
@available(iOS 16.1, *)
final class SessionRecordingContentStateTests: XCTestCase {
    func testContentStateRoundTripsIntact() throws {
        let started = Date(timeIntervalSince1970: 1_756_000_000)
        let original = SessionRecordingAttributes.ContentState(
            meetingTitle: "Weekly sync",
            startedAt: started
        )

        let encoded = try JSONEncoder().encode(original)
        let decoded = try JSONDecoder().decode(
            SessionRecordingAttributes.ContentState.self, from: encoded
        )

        XCTAssertEqual(decoded.meetingTitle, "Weekly sync")
        XCTAssertEqual(
            decoded.startedAt.timeIntervalSince1970,
            started.timeIntervalSince1970,
            accuracy: 0.001
        )
    }

    func testAttributesCarryMeetingIdThroughRoundTrip() throws {
        let attributes = SessionRecordingAttributes(meetingId: "meeting-42")
        let encoded = try JSONEncoder().encode(attributes)
        let decoded = try JSONDecoder().decode(
            SessionRecordingAttributes.self, from: encoded
        )
        XCTAssertEqual(decoded.meetingId, "meeting-42")
    }

    func testEmptyTitleStillRoundTripsWithoutCrash() throws {
        // Regression: `read_meeting_title_and_start` returns "" on lookup
        // miss (see the T9 review's minor note — now warn-logged on the
        // Rust side, but the empty string still has to serialize cleanly
        // rather than crash the activity).
        let empty = SessionRecordingAttributes.ContentState(
            meetingTitle: "", startedAt: Date()
        )
        let encoded = try JSONEncoder().encode(empty)
        let decoded = try JSONDecoder().decode(
            SessionRecordingAttributes.ContentState.self, from: encoded
        )
        XCTAssertEqual(decoded.meetingTitle, "")
    }

    func testHashableIdentityHoldsAcrossEqualStates() {
        let a = SessionRecordingAttributes.ContentState(
            meetingTitle: "t", startedAt: Date(timeIntervalSince1970: 1)
        )
        let b = SessionRecordingAttributes.ContentState(
            meetingTitle: "t", startedAt: Date(timeIntervalSince1970: 1)
        )
        XCTAssertEqual(a, b)
        XCTAssertEqual(a.hashValue, b.hashValue)
    }
}
