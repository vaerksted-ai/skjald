/**
 * One JSON object per line on stdout (info/warn) or stderr (error).
 *
 * The shape is fixed so the Alloy pipeline (cloud/deploy/observability) can parse it with one
 * stage.json and so a Loki query never has to guess a key:
 *   time   ISO 8601, becomes the entry timestamp
 *   level  info | warn | error, becomes a label
 *   evt    a stable snake_case event name (job_done, job_failed, route_fallback, ...)
 *   svc    always "skjald-cloud"
 * plus whatever fields the event carries. Never log audio, transcripts, tokens or keys.
 */
export type Level = "info" | "warn" | "error";

export function logLine(level: Level, evt: string, fields: Record<string, unknown> = {}): string {
  return JSON.stringify({ time: new Date().toISOString(), level, svc: "skjald-cloud", evt, ...fields });
}

export function log(level: Level, evt: string, fields: Record<string, unknown> = {}): void {
  const line = logLine(level, evt, fields);
  if (level === "error") console.error(line);
  else console.log(line);
}
