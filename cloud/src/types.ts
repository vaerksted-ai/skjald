import { z } from "zod";

// Mirrors frontend/src-tauri/src/cloud_processing.rs. Change both together.

export const JobRequest = z.object({
  language: z.string().default("auto"),
  vocabulary: z.array(z.string().max(80)).max(200).default([]),
  markersMs: z.array(z.number().int().nonnegative()).max(1000).default([]),
  source: z.enum(["iphone", "ipad", "mac", "watch"]),
  // The meeting's summary language; absent lets the model follow the transcript.
  summaryLanguage: z.string().max(40).optional(),
  // How many people the person said were in the room. A cap on the voices kept, never a target:
  // absent lets the service work it out. The app's ceiling is ten, so more than that changes nothing.
  speakerCount: z.number().int().positive().max(20).optional(),
  // The other attendees of the calendar event the meeting is linked to (never the person). Spelling hints for the
  // write-up only; absent or empty when the meeting has no calendar event. Additive: older clients leave it out.
  attendees: z.array(z.string().max(120)).max(20).default([]),
  // Speaker diarization in the service (contract v3). false: skip it, every line's speaker stays null.
  diarize: z.boolean().default(true),
});
export type JobRequest = z.infer<typeof JobRequest>;

export const JobState = z.enum(["queued", "transcribing", "writing", "done", "failed", "cancelled"]);
export type JobState = z.infer<typeof JobState>;

export const ResultLine = z.object({
  start: z.number(),
  end: z.number(),
  speaker: z.string().nullable(),
  text: z.string(),
});
export type ResultLine = z.infer<typeof ResultLine>;

// One entry per diarized speaker (contract v3). `embedding` is L2-normalised, from the same model the app
// uses for voice prints (`embeddingModel`), so the device can match it; [] when the speaker spoke too little.
export const SpeakerResult = z.object({
  id: z.string(),
  seconds: z.number(),
  embedding: z.array(z.number()),
  embeddingModel: z.string(),
});
export type SpeakerResult = z.infer<typeof SpeakerResult>;

// The outcome as the local writer's SessionOutcome carries it: items with an optional moment.
export const OutcomeItem = z.object({
  t: z.number().nullable(),
  text: z.string(),
  owner: z.string().nullable(),
});
// A topic of the summary: a short heading and bullets, each with the moment it was said. Optional and additive
// (contract v3): `summary` stays, flat, for clients that do not read it.
export const OutcomeSection = z.object({
  heading: z.string(),
  items: z.array(z.object({ t: z.number().nullable(), text: z.string() })),
});
export const Outcome = z.object({
  summary: z.string(),
  sections: z.array(OutcomeSection).optional(),
  decisions: z.array(OutcomeItem),
  actions: z.array(OutcomeItem),
});
export type Outcome = z.infer<typeof Outcome>;

// Which engine heard the audio (contract v3 addition, optional: absent means the general provider, as always). Present only for
// a job that went through the Danish engine (hviske on our host, dormant behind HVISKE_CLOUD_ENABLED, see hviske.ts):
// "hviske" every chunk, "provider" every chunk fell back to the general provider, "mixed" some of each.
export const Transcription = z.object({
  engine: z.enum(["hviske", "provider", "mixed"]),
  model: z.string().nullable(),
});
export type Transcription = z.infer<typeof Transcription>;
