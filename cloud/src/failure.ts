/**
 * What a person is told when a job failed. The worker stores the raw cause (an exception message,
 * up to 500 characters: ffmpeg or provider text, internal markers like `instance_lost`) in
 * `jobs.error` for the logs; none of that goes to the app. `GET /v1/jobs/{id}/result` answers 409
 * with one of these codes and a plain sentence instead.
 */
export type FailureCode = "audio_too_long" | "quota_exceeded" | "unreadable_audio" | "interrupted" | "processing_failed";

const FAILURES: Record<FailureCode, string> = {
  audio_too_long: "This recording is longer than Skjald Cloud accepts.",
  quota_exceeded: "Your plan's words ran out before this recording was finished.",
  unreadable_audio: "The audio in this recording could not be read.",
  interrupted: "Skjald Cloud was interrupted while working on this. Try again.",
  processing_failed: "Skjald Cloud could not process this recording.",
};

export function describeFailure(stored: string | null | undefined): { code: FailureCode; message: string } {
  const raw = (stored ?? "").trim();
  let code: FailureCode = "processing_failed";
  if (raw === "audio_too_long") code = "audio_too_long";
  else if (raw === "quota_exceeded") code = "quota_exceeded";
  else if (raw === "The audio file has no readable duration") code = "unreadable_audio";
  else if (raw === "instance_lost" || raw === "audio_lost" || /service restarted/i.test(raw)) code = "interrupted";
  return { code, message: FAILURES[code] };
}
