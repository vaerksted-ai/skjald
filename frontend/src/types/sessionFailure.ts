// Frozen twin of the Rust `FailureReason` enum in
// frontend/src-tauri/src/audio/failure_reason.rs. If either side changes,
// the Rust test `typescript_twin_stays_in_sync` fails loudly.
//
// Rule (arch spec §4): raw errors never leak to the UI. `unknown` is a
// fallback for unhandled cases; more than three `unknown` emissions in real
// usage means the enumeration is incomplete — extend the union, do not lean
// on `unknown`. Copy is frozen (Designer Direction C failure treatment
// consumes these exact strings).

export type SessionFailureReason =
  | "mic_access_denied"
  | "mic_access_lost"
  | "notification_handler_dropped"
  | "app_cold_start_too_slow"
  | "disk_full"
  | "transcription_pipeline_error"
  | "background_terminated"
  | "unknown";

export const SESSION_FAILURE_REASONS: readonly SessionFailureReason[] = [
  "mic_access_denied",
  "mic_access_lost",
  "notification_handler_dropped",
  "app_cold_start_too_slow",
  "disk_full",
  "transcription_pipeline_error",
  "background_terminated",
  "unknown",
] as const;

export const USER_FACING_FAILURE_REASON: Record<SessionFailureReason, string> = {
  mic_access_denied: "Failed — microphone access denied",
  mic_access_lost: "Failed — microphone was disconnected mid-call",
  notification_handler_dropped: "Failed — couldn't start recording from notification",
  app_cold_start_too_slow: "Failed — recording didn't start in time",
  disk_full: "Failed — not enough storage",
  transcription_pipeline_error: "Failed — transcription couldn't run",
  background_terminated: "Failed — iOS stopped recording in background",
  unknown: "Failed — recording error",
};

/**
 * Render the user-facing string for a failure reason coming off the
 * `session-transition` event or the `failure_reason` column, tolerating an
 * unknown value with the same "Failed — recording error" fallback the Rust
 * enum uses for its `Unknown` variant.
 */
export function userFacingFailureReason(reason: string | null | undefined): string {
  if (!reason) return USER_FACING_FAILURE_REASON.unknown;
  if (reason in USER_FACING_FAILURE_REASON) {
    return USER_FACING_FAILURE_REASON[reason as SessionFailureReason];
  }
  return USER_FACING_FAILURE_REASON.unknown;
}
