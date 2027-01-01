/** Shapes of the Cloud API (cloud/docs/contract-v3.md, cloud/src/types.ts). */

export type JobState = "queued" | "transcribing" | "writing" | "done" | "failed" | "cancelled";

export interface ResultLine {
  start: number;
  end: number;
  speaker: string | null;
  text: string;
}

export interface OutcomeItem {
  t: number | null;
  text: string;
  owner?: string | null;
}

export interface Outcome {
  summary: string;
  sections?: Array<{ heading: string; items: Array<{ t: number | null; text: string }> }>;
  decisions: OutcomeItem[];
  actions: OutcomeItem[];
}

export interface JobResult {
  transcript: ResultLine[];
  outcome: Outcome;
}

export interface Me {
  account: { id: string; email: string | null };
  tier: { id: string; name: string; wordsPerPeriod: number } | null;
  usage: { words: number; limitWords: number; periodEnd: string | null } | null;
  trial: { wordsLeft: number } | null;
}

/** What the browser keeps of a meeting: the words, never the audio. */
export interface SavedSession {
  id: string;
  title: string;
  createdAt: string; // ISO
  durationSeconds: number | null;
  language: string; // meeting language ("auto" or an ISO code)
  transcript: ResultLine[];
  outcome: Outcome;
}
