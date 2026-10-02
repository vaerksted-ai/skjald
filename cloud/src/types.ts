import { z } from "zod";

// Mirrors frontend/src-tauri/src/cloud_processing.rs. Change both together.

export const JobRequest = z.object({
  language: z.string().default("auto"),
  vocabulary: z.array(z.string().max(80)).max(200).default([]),
  markersMs: z.array(z.number().int().nonnegative()).max(1000).default([]),
  source: z.enum(["iphone", "ipad", "mac", "watch"]),
  // The meeting's summary language; absent lets the model follow the transcript.
  summaryLanguage: z.string().max(40).optional(),
});
export type JobRequest = z.infer<typeof JobRequest>;

export const JobState = z.enum(["queued", "transcribing", "writing", "done", "failed"]);
export type JobState = z.infer<typeof JobState>;

export const ResultLine = z.object({
  start: z.number(),
  end: z.number(),
  speaker: z.string().nullable(),
  text: z.string(),
});
export type ResultLine = z.infer<typeof ResultLine>;

// The outcome as the local writer's SessionOutcome carries it: items with an optional moment.
export const OutcomeItem = z.object({
  t: z.number().nullable(),
  text: z.string(),
  owner: z.string().nullable(),
});
export const Outcome = z.object({
  summary: z.string(),
  decisions: z.array(OutcomeItem),
  actions: z.array(OutcomeItem),
});
export type Outcome = z.infer<typeof Outcome>;
