import type { OutcomeItem, SavedSession } from "../types";

/** Everything an export holds, resolved. Port of `Doc` in skjald-core/src/sharing/export.rs. */
export interface Item {
  t: number | null;
  text: string;
}
export interface Line {
  t: number | null;
  speaker: string | null;
  text: string;
}
export interface Doc {
  title: string;
  /** "Mon 14 December 2026 · 10:32 · 48 min" */
  meta: string;
  summary: string;
  /** The summary by topic, when the service sent topics. Exports use these before `summary`. */
  sections: Array<{ heading: string; items: Item[] }>;
  decisions: Item[];
  actions: Item[];
  lines: Line[];
}

export interface Include {
  outcome: boolean;
  transcript: boolean;
}

/** 75 -> "01:15", 3725 -> "1:02:05". */
export function clock(t: number): string {
  const s = Math.max(0, Math.floor(t));
  if (s >= 3600) return `${Math.floor(s / 3600)}:${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** "[01:15] " or "" when there is no moment. */
export function stamp(t: number | null): string {
  return t !== null && t >= 0 ? `[${clock(t)}] ` : "";
}

/** The service names voices S1, S2 ... by first appearance; people read "Speaker 1". */
export function speakerLabel(id: string | null): string | null {
  if (!id) return null;
  const m = /^S(\d+)$/.exec(id);
  return m ? `Speaker ${m[1]}` : id;
}

const withOwner = (i: OutcomeItem): Item => ({ t: i.t, text: i.owner ? `${i.text} (${i.owner})` : i.text });

export function buildDoc(s: SavedSession, locale = "en-GB"): Doc {
  const when = new Date(s.createdAt);
  const meta = [
    `${when.toLocaleDateString(locale, { weekday: "short", day: "numeric", month: "long", year: "numeric" })} · ${when.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" })}`,
  ];
  if (s.durationSeconds && s.durationSeconds > 0) meta.push(`${Math.max(1, Math.round(s.durationSeconds / 60))} min`);
  return {
    title: s.title,
    meta: meta.join(" · "),
    summary: s.outcome.summary,
    sections: (s.outcome.sections ?? []).map((g) => ({ heading: g.heading, items: g.items.map((i) => ({ t: i.t, text: i.text })) })),
    decisions: s.outcome.decisions.map(withOwner),
    actions: s.outcome.actions.map(withOwner),
    lines: s.transcript.map((l) => ({ t: l.start, speaker: speakerLabel(l.speaker), text: l.text })),
  };
}

/** A file name that is safe on Windows. */
export function safeFileName(title: string): string {
  // eslint-disable-next-line no-control-regex
  const cleaned = title.replace(/[/\\:*?"<>|\u0000-\u001f]/g, "-").trim().replace(/^\.+|\.+$/g, "");
  return cleaned ? [...cleaned].slice(0, 120).join("") : "Skjald session";
}

/** The outcome as plain text, for Copy. */
export function outcomeText(doc: Doc): string {
  const out: string[] = [doc.title, doc.meta, ""];
  if (doc.sections.length) {
    for (const g of doc.sections) out.push(g.heading, ...g.items.map((i) => `- ${stamp(i.t)}${i.text}`), "");
  } else if (doc.summary) out.push("Summary", doc.summary, "");
  if (doc.decisions.length) out.push("Decisions", ...doc.decisions.map((i, n) => `${n + 1}. ${stamp(i.t)}${i.text}`), "");
  if (doc.actions.length) out.push("Actions", ...doc.actions.map((i) => `- ${stamp(i.t)}${i.text}`), "");
  return out.join("\n").trim() + "\n";
}
