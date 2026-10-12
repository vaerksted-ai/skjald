import type { Migration } from "./types.js";

/**
 * Migrations for: which engine transcribed a job (hviske.ts).
 * Reserved version range: 600 to 649. Append only; never edit a step that has shipped.
 */
export const TRANSCRIBE_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 600,
    name: "jobs_transcribed_by",
    // 'hviske' | 'provider' | 'mixed' when the Danish engine was tried; null for every other job (the general provider, as before).
    // No transcript text: it stays after the 24 h purge as ledger metadata like jobs.model.
    sql: "ALTER TABLE jobs ADD COLUMN IF NOT EXISTS transcribed_by text",
  },
];
