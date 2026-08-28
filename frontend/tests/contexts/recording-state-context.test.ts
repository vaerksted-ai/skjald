import { describe, expect, test } from "bun:test";
import {
  RecordingStatus,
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
