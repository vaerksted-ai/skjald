/**
 * The pure rules of the announcement card (design handoff v4, "Record and
 * announcement"): who has to agree, when Confirm is allowed and what it says,
 * and the consent record that is kept with the session.
 */
import type { ConsentWording } from './consentWording';
import type { ConsentParticipant, ConsentRecord } from './recordingSession';

const key = (name: string) => name.toLocaleLowerCase();

/** "  Mette   Jensen " -> "Mette Jensen". */
export function normaliseName(raw: string): string {
  return raw.trim().replace(/\s+/g, ' ');
}

/** Adds someone who has not agreed yet. Blank names and names already on the list (any case) change nothing. */
export function addParticipant(list: ConsentParticipant[], raw: string): ConsentParticipant[] {
  const name = normaliseName(raw);
  if (!name || list.some((p) => key(p.name) === key(name))) return list;
  return [...list, { name, agreed: false }];
}

export function removeParticipant(list: ConsentParticipant[], name: string): ConsentParticipant[] {
  return list.filter((p) => key(p.name) !== key(name));
}

export function toggleParticipant(list: ConsentParticipant[], name: string): ConsentParticipant[] {
  return list.map((p) => (key(p.name) === key(name) ? { ...p, agreed: !p.agreed } : p));
}

/** Calendar attendees become the list, unless someone has been added by hand already. */
export function seedParticipants(list: ConsentParticipant[], names: string[]): ConsentParticipant[] {
  if (list.length) return list;
  return names.reduce(addParticipant, list);
}

export interface ConfirmState {
  label: string;
  /** Confirm does nothing until this is true. */
  enabled: boolean;
}

/**
 * Elsewhere one button says "I announced it". Where everyone must agree
 * (`strict`) it waits on the people ticked off, and on someone being there at all.
 */
export function confirmState(strict: boolean, participants: ConsentParticipant[]): ConfirmState {
  if (!strict) return { label: 'I announced it', enabled: true };
  if (!participants.length) return { label: 'Add who is in the room', enabled: false };
  const waiting = participants.filter((p) => !p.agreed).length;
  if (waiting) return { label: `Waiting on ${waiting} of ${participants.length}`, enabled: false };
  return { label: 'Everyone agreed', enabled: true };
}

// The strict hint promises that nothing is kept; that is only true while the
// backend is holding the audio in memory (see consentService.persistenceState).
const HINT_ELSEWHERE = 'Already recording. Read this out, then confirm and it is kept with the announcement logged.';
const HINT_STRICT_HELD = 'Everyone has to agree here, so nothing is kept until they do.';
// Not in the prototype: a recording that began without the hold (started from a
// notification, or the backend refused it) must not claim the guarantee.
const HINT_STRICT_NOT_HELD =
  'Everyone has to agree here. This recording was already running before it could be held, so what it has captured so far is being saved.';

export function announcementHint(strict: boolean, held: boolean): string {
  if (!strict) return HINT_ELSEWHERE;
  return held ? HINT_STRICT_HELD : HINT_STRICT_NOT_HELD;
}

/** The consent record kept with the session: who agreed (where everyone must), when, in which language. */
export function buildConsentRecord(input: {
  announcedAt: string;
  wording: ConsentWording;
  strict: boolean;
  participants: ConsentParticipant[];
}): ConsentRecord {
  const { announcedAt, wording, strict, participants } = input;
  return {
    announcedAt,
    region: wording.region,
    language: wording.language,
    wording: wording.text,
    strict,
    participants: strict ? participants.map(({ name, agreed }) => ({ name, agreed })) : [],
  };
}

/** How long before an event starts that pressing Record still means "this meeting". */
const LEAD_MS = 30 * 60 * 1000;

export interface CalendarEventPeople {
  start: string;
  end: string;
  attendees: string[];
}

/**
 * The attendees of the meeting being recorded: the event happening now (latest
 * start wins when they overlap), else the next one starting within half an hour.
 */
export function attendeesForMoment(events: CalendarEventPeople[], now: Date): string[] {
  const t = now.getTime();
  const timed = events
    .map((e) => ({ e, start: Date.parse(e.start), end: Date.parse(e.end) }))
    .filter(({ start, end }) => Number.isFinite(start) && Number.isFinite(end));
  const running = timed.filter(({ start, end }) => start <= t && t < end).sort((a, b) => b.start - a.start);
  const soon = timed.filter(({ start }) => start > t && start - t <= LEAD_MS).sort((a, b) => a.start - b.start);
  const pick = running[0] ?? soon[0];
  return pick ? pick.e.attendees : [];
}
