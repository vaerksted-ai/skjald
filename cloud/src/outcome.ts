import { Outcome, type ResultLine } from "./types.js";
import type { OpenRouter } from "./openrouter.js";

const SYSTEM = `You write the outcome of a meeting from its transcript.
Return only JSON: {"summary": string, "decisions": [{"t": number|null, "text": string}], "actions": [{"t": number|null, "text": string, "owner": string|null}]}.
"t" is the second in the recording the item refers to, taken from the [mm:ss] stamps. Use null when unsure.
"owner" is who the task is for, only when the transcript says so.
Do not invent decisions or tasks. Empty arrays are fine. Write in the requested language; if none, in the language of the transcript.`;

export function stamp(seconds: number): string {
  const s = Math.floor(seconds);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

export function transcriptText(lines: ResultLine[]): string {
  return lines.map((l) => `[${stamp(l.start)}] ${l.speaker ? l.speaker + ": " : ""}${l.text}`).join("\n");
}

/** Tolerates a fenced block, which some models add despite response_format. */
export function parseOutcome(raw: string): Outcome {
  const body = raw.trim().replace(/^```(?:json)?\s*/i, "").replace(/\s*```$/, "");
  const json = JSON.parse(body) as Record<string, unknown>;
  const items = (v: unknown, withOwner: boolean) =>
    (Array.isArray(v) ? v : []).flatMap((i) => {
      const o = (typeof i === "string" ? { text: i } : i) as Record<string, unknown>;
      if (typeof o.text !== "string" || !o.text.trim()) return [];
      return [{ t: typeof o.t === "number" ? o.t : null, text: o.text.trim(), owner: withOwner && typeof o.owner === "string" ? o.owner : null }];
    });
  return Outcome.parse({ summary: String(json.summary ?? "").trim(), decisions: items(json.decisions, false), actions: items(json.actions, true) });
}

export async function writeOutcome(or: OpenRouter, lines: ResultLine[], language?: string, model?: string, signal?: AbortSignal): Promise<{ outcome: Outcome; costUsd: number }> {
  const user = `${language ? `Language: ${language}\n\n` : ""}Transcript:\n${transcriptText(lines)}`;
  const { text, costUsd } = await or.chat(SYSTEM, user, model, signal);
  return { outcome: parseOutcome(text), costUsd };
}
