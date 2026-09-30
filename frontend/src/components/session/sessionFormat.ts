import type { RetentionPeriod, RetentionSchedule } from '@/services/sessionService';

/**
 * The wording of the session view's shared pieces (facts line, Details, Ask),
 * kept free of React so the rules can be tested on their own.
 */

/** "12:41", or "1:02:41" past an hour; empty when the moment is unknown (a note typed after the recording has t -1). */
export function formatMoment(t: number | null): string {
  if (t === null || !Number.isFinite(t) || t < 0) return '';
  const s = Math.floor(t);
  const h = Math.floor(s / 3600);
  const pad = (n: number) => String(n).padStart(2, '0');
  const rest = `${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
  return h > 0 ? `${h}:${rest}` : rest;
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "3 of 4 speakers named"; nothing when no voice was separated. */
export function speakersNamedLine(named: number, total: number): string | null {
  if (total <= 0) return null;
  return `${Math.min(named, total)} of ${total} ${total === 1 ? 'speaker' : 'speakers'} named`;
}

/** "2 notes · 3 markers", leaving out whichever is zero. */
export function notesMarkersLine(notes: number, markers: number): string | null {
  const parts = [
    notes > 0 ? plural(notes, 'note', 'notes') : null,
    markers > 0 ? plural(markers, 'marker', 'markers') : null,
  ].filter((part): part is string => part !== null);
  return parts.length > 0 ? parts.join(' · ') : null;
}

/** The facts under the session title, before the "Details" link. */
export function factsParts(facts: {
  languages: string[];
  speakersNamed: number;
  speakersTotal: number;
  notes: number;
  markers: number;
}): string[] {
  return [
    facts.languages.join(', '),
    speakersNamedLine(facts.speakersNamed, facts.speakersTotal),
    notesMarkersLine(facts.notes, facts.markers),
  ].filter((part): part is string => !!part);
}

/** The Speakers card's summary line. */
export function speakersSummary(named: number, total: number, device: string): string {
  return `${Math.min(named, total)} of ${total} named · separated on this ${device}. Name one and it is named in every session.`;
}

/** "42% of talk · 118 lines"; only the first row says what the percentage is of. */
export function speakerMeta(share: number, lines: number, first: boolean): string {
  return `${Math.round(share * 100)}%${first ? ' of talk' : ''} · ${plural(lines, 'line', 'lines')}`;
}

/** "Clear" for a named voice, else "Name Mette" (a calendar guess) or just "Name". */
export function speakerAction(named: boolean, suggestion: string | undefined): string {
  if (named) return 'Clear';
  return suggestion ? `Name ${suggestion}` : 'Name';
}

/** The disc's letter: a name's first letter, or what follows "Speaker" in a placeholder. */
export function speakerInitial(name: string, named: boolean): string {
  return named ? (name[0] ?? '').toUpperCase() : name.replace(/^Speaker\s*/, '').slice(0, 2);
}

/** A marker carries only a moment, so it is labelled with the line being said then. */
export function describeMarkers(
  markers: { t: number }[],
  lines: { t: number | null; text: string }[],
): { t: number; text: string }[] {
  return markers.map((m) => {
    const line = [...lines].reverse().find((l) => l.t !== null && l.t <= m.t) ?? lines[0];
    return { t: m.t, text: line?.text ?? 'Marked moment' };
  });
}

/**
 * Calendar first names for the unnamed voices, in talk order, skipping names
 * already given to another voice: `{ voiceId: 'Mette' }`.
 */
export function assignGuesses(
  voices: { id: string; name: string; named: boolean }[],
  guesses: string[],
): Record<string, string> {
  const taken = voices.filter((v) => v.named).map((v) => v.name.toLowerCase());
  const free = guesses.filter((g) => !taken.includes(g.toLowerCase()));
  const assigned: Record<string, string> = {};
  voices
    .filter((v) => !v.named)
    .forEach((v, i) => {
      if (free[i]) assigned[v.id] = free[i];
    });
  return assigned;
}

const PERIOD_DAYS: Record<Exclude<RetentionPeriod, 'keep'>, string> = { '7d': '7', '30d': '30', '90d': '90' };

function megabytes(bytes: number): string {
  return `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MB`;
}

/**
 * The "Where it lives" sentence, built from the real keep-and-delete schedule
 * and the tag's rule. Retention counts from the day the session was recorded.
 */
export function whereItLives(state: {
  retention: RetentionSchedule | null;
  audioBytes: number | null;
  hasAudio: boolean;
  tag: string | null;
  ruleDestination: string | null;
  onPhone: boolean;
}): string {
  const { retention, audioBytes, hasAudio, tag, ruleDestination, onPhone } = state;
  const sentences: string[] = [];

  if (!hasAudio) {
    sentences.push('The recording has been dropped; the text is kept.');
  } else if (retention?.deleteAudioAfterOutcome) {
    sentences.push('The recording is dropped once the outcome is written.');
  } else if (retention && retention.audio !== 'keep') {
    sentences.push(`The recording is dropped ${PERIOD_DAYS[retention.audio]} days after it was made.`);
  } else {
    sentences.push(`The recording is kept here${audioBytes ? ` — ${megabytes(audioBytes)}` : ''}.`);
  }
  if (retention && retention.text !== 'keep') {
    sentences.push(`The text is deleted ${PERIOD_DAYS[retention.text]} days after it was made.`);
  }

  sentences.push(
    tag && ruleDestination
      ? `${tag} sends the outcome to ${ruleDestination} on its own; the recording never goes.`
      : `Nothing is sent until you ${onPhone ? 'tap' : 'click'} Send; the recording never goes.`,
  );
  return sentences.join(' ');
}

/** "All 24 sessions". */
export function allSessionsLabel(count: number): string {
  return `All ${plural(count, 'session', 'sessions')}`;
}

/** Suggested first questions ("Try"), per scope. */
export const ASK_SUGGESTIONS = {
  session: ['What did we actually decide?', 'What did I commit to?', 'What was left unresolved?'],
  all: ['What did we decide this week?', 'What is still open?'],
} as const;
