import { Outcome, type ResultLine } from "./types.js";
import type { OpenRouter } from "./openrouter.js";

const SYSTEM = `You write the outcome of a meeting from its transcript.
Return only JSON: {"sections": [{"heading": string, "items": [{"t": number|null, "text": string}]}], "decisions": [{"t": number|null, "text": string}], "actions": [{"t": number|null, "text": string, "owner": string|null}]}.
"sections" is the summary: 2-5 topics in the order they came up. "heading" is 2-5 words, a noun phrase. Each topic has 2-4 items, each one short sentence of fact (who, what, numbers, outcome), no filler, no introduction or closing remark.
"t" is the second in the recording the item refers to, taken from the [mm:ss] stamps. Use null when unsure.
"owner" is who the task is for, only when the transcript says so.
If "Attendees" are listed, they are how the people in the meeting spell their names: use that spelling when the transcript has a name that sounds like one. They are not a list of who spoke, and do not add a person who is not in the transcript.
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
  const sections = (Array.isArray(json.sections) ? json.sections : []).flatMap((g) => {
    const o = g as Record<string, unknown>;
    const list = items(o?.items, false).map(({ t, text }) => ({ t, text }));
    return list.length ? [{ heading: String(o.heading ?? "").trim(), items: list }] : [];
  });
  // `summary` stays a flat paragraph (the topics' sentences) for clients that do not read `sections`.
  const summary = sections.length ? sections.flatMap((g) => g.items.map((i) => i.text)).join(" ") : String(json.summary ?? "").trim();
  return Outcome.parse({ summary, ...(sections.length ? { sections } : {}), decisions: items(json.decisions, false), actions: items(json.actions, true) });
}

/**
 * A moment the model wrote that no line of the transcript has is set to null: the point stays and does not claim
 * a place in the recording it never had. Whole seconds are shown, so one second either way still counts.
 */
export function checkMoments(outcome: Outcome, lines: ResultLine[]): Outcome {
  const known = new Set(lines.map((l) => Math.floor(l.start)));
  const ok = (t: number | null): number | null => (t !== null && [t - 1, t, t + 1].some((s) => known.has(s)) ? t : null);
  return {
    ...outcome,
    ...(outcome.sections ? { sections: outcome.sections.map((g) => ({ ...g, items: g.items.map((i) => ({ ...i, t: ok(i.t) })) })) } : {}),
    decisions: outcome.decisions.map((i) => ({ ...i, t: ok(i.t) })),
    actions: outcome.actions.map((i) => ({ ...i, t: ok(i.t) })),
  };
}

/** The user message: language, the invite's attendee names as spelling hints (when there are any), then the transcript. */
export function outcomePrompt(lines: ResultLine[], language?: string, attendees: string[] = []): string {
  const names = attendees.map((n) => n.trim()).filter(Boolean);
  return `${language ? `Language: ${language}\n\n` : ""}${names.length ? `Attendees: ${names.join(", ")}\n\n` : ""}Transcript:\n${transcriptText(lines)}`;
}

export async function writeOutcome(or: OpenRouter, lines: ResultLine[], language?: string, model?: string, signal?: AbortSignal, attendees: string[] = []): Promise<{ outcome: Outcome; costUsd: number }> {
  const user = outcomePrompt(lines, language, attendees);
  const { text, costUsd } = await or.chat(SYSTEM, user, model, signal);
  return { outcome: checkMoments(parseOutcome(text), lines), costUsd };
}
