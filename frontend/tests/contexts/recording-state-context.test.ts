import { describe, expect, test } from "bun:test";
import {
  RecordingStatus,
  projectFromCurrentSession,
  statusFromTransition,
} from "../../src/contexts/RecordingStateContext";

/**
 * The projection contract the T2 → T5 → T6 chain rides on: every
 * `session-transition` payload must map to exactly one `RecordingStatus`.
 *
 * These assertions are the regression net for Magnus's vanishing-session
 * scenario — if a lifecycle state ever renders as `IDLE` after a refresh
 * mid-`capturing`, it starts here.
 */
describe("statusFromTransition (T6 projection)", () => {
  test("intended → STARTING", () => {
    expect(statusFromTransition("intended")).toBe(RecordingStatus.STARTING);
  });

  test("capturing → RECORDING (refresh mid-capturing must never show IDLE)", () => {
    // This is the exact scenario the mount-priming path exercises:
    // get_current_session returns state='capturing', which must project to
    // RECORDING so the UI reflects reality, not the initial idle state.
    expect(statusFromTransition("capturing")).toBe(RecordingStatus.RECORDING);
    expect(statusFromTransition("capturing")).not.toBe(RecordingStatus.IDLE);
  });

  test("finalizing without stage → STOPPING", () => {
    expect(statusFromTransition("finalizing")).toBe(RecordingStatus.STOPPING);
  });

  test("finalizing(stopping) → STOPPING", () => {
    expect(statusFromTransition("finalizing", "stopping")).toBe(
      RecordingStatus.STOPPING,
    );
  });

  test("finalizing(processing) → PROCESSING_TRANSCRIPTS", () => {
    expect(statusFromTransition("finalizing", "processing")).toBe(
      RecordingStatus.PROCESSING_TRANSCRIPTS,
    );
  });

  test("finalizing(saving) → SAVING", () => {
    expect(statusFromTransition("finalizing", "saving")).toBe(
      RecordingStatus.SAVING,
    );
  });

  test("saved → COMPLETED", () => {
    expect(statusFromTransition("saved")).toBe(RecordingStatus.COMPLETED);
  });

  test("stopped → COMPLETED (clean abort renders the same terminal)", () => {
    expect(statusFromTransition("stopped")).toBe(RecordingStatus.COMPLETED);
  });

  test("failed → ERROR", () => {
    expect(statusFromTransition("failed")).toBe(RecordingStatus.ERROR);
  });
});

/**
 * Reviewer B5: mount-priming regression net for the vanishing-session bug.
 *
 * The mount pipeline is:
 *   invoke('get_current_session')  →  projectFromCurrentSession  →  setState
 *
 * If any link in that chain projects a `capturing` row to IDLE, the sidebar
 * and status bar go dark after a refresh mid-recording — Magnus's exact
 * complaint. These tests pin the projection function directly (the effect
 * calls it verbatim), so a regression fails CI without needing jsdom /
 * testing-library for a full component mount. The reviewer accepted this
 * factoring in the T5→T6 shape spec: pure projection is the contract.
 */
describe("projectFromCurrentSession (mount priming — Magnus regression net)", () => {
  test("capturing session → status=RECORDING, isRecording=true (the exact vanishing-session case)", () => {
    // Simulates `invoke('get_current_session')` returning a live capturing
    // row after a page refresh. If this returns IDLE we're back in the
    // regression Magnus flagged.
    const projected = projectFromCurrentSession({
      meeting_id: "m-1",
      state: "capturing",
      finalizing_stage: null,
      started_at: "2026-08-28T12:00:00Z",
    });
    expect(projected).not.toBeNull();
    expect(projected!.status).toBe(RecordingStatus.RECORDING);
    expect(projected!.status).not.toBe(RecordingStatus.IDLE);
    expect(projected!.isRecording).toBe(true);
    expect(projected!.isActive).toBe(true);
    expect(projected!.currentMeetingId).toBe("m-1");
  });

  test("intended session → status=STARTING, meeting id retained", () => {
    const projected = projectFromCurrentSession({
      meeting_id: "m-2",
      state: "intended",
      finalizing_stage: null,
      started_at: null,
    });
    expect(projected!.status).toBe(RecordingStatus.STARTING);
    expect(projected!.isRecording).toBe(false);
    expect(projected!.currentMeetingId).toBe("m-2");
  });

  test("finalizing(saving) session → status=SAVING, isRecording=true", () => {
    // finalizing mid-refresh must still count as an in-flight session so
    // the UI keeps showing the row.
    const projected = projectFromCurrentSession({
      meeting_id: "m-3",
      state: "finalizing",
      finalizing_stage: "saving",
      started_at: "2026-08-28T12:00:00Z",
    });
    expect(projected!.status).toBe(RecordingStatus.SAVING);
    expect(projected!.isRecording).toBe(true);
    expect(projected!.isActive).toBe(false);
    expect(projected!.currentMeetingId).toBe("m-3");
  });

  test("terminal states clear currentMeetingId (no stale live id)", () => {
    for (const state of ["saved", "failed", "stopped"] as const) {
      const projected = projectFromCurrentSession({
        meeting_id: "m-4",
        state,
        finalizing_stage: null,
        started_at: null,
      });
      expect(projected!.currentMeetingId).toBeNull();
    }
  });

  test("null session → null (mount stays at initial IDLE)", () => {
    expect(projectFromCurrentSession(null)).toBeNull();
  });

  test("consistency invariant: no state has isRecording=true with status=IDLE", () => {
    // Reviewer regression on the old fallback branch: it wrote
    // `isRecording=true` while leaving `status=IDLE`. Pure projection
    // makes that combination impossible — every field is derived from
    // the same `state` in one place.
    for (const state of [
      "intended",
      "capturing",
      "finalizing",
      "saved",
      "failed",
      "stopped",
    ] as const) {
      const projected = projectFromCurrentSession({
        meeting_id: "m-x",
        state,
        finalizing_stage: null,
        started_at: null,
      });
      if (projected!.isRecording) {
        expect(projected!.status).not.toBe(RecordingStatus.IDLE);
      }
    }
  });
});
