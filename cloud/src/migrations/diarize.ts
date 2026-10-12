import type { Migration } from "./types.js";

/**
 * Migrations for: diarization results.
 * Reserved version range: 400 to 499. Append only; never edit a step that has shipped.
 * They run after every lower-numbered step (the base steps 1 and 2 and any earlier range), so
 * they may reference tables created there.
 */
export const DIARIZE_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 401,
    name: "jobs_speakers",
    // [{id: "S1", seconds, embedding: number[], embeddingModel}] as the result route returns them. Null: not diarized.
    sql: "ALTER TABLE jobs ADD COLUMN IF NOT EXISTS speakers jsonb",
  },
];
