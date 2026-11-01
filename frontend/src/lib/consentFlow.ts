/**
 * The pure rules of the announcement card (design handoff v4, "Record and
 * announcement"): who has to agree, when Confirm is allowed and what it says,
 * and the consent record that is kept with the session.
 */
import { announcedText, type ConsentWording } from './consentWording';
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
  /** Record does nothing until this is true. */
  enabled: boolean;
}

/**
 * The Record button. Elsewhere it just says Record. Where everyone must agree (`strict`)
 * it waits on the people ticked off ("2 of 4 agreed"), and on someone being there at all.
 */
export function confirmState(strict: boolean, participants: ConsentParticipant[]): ConfirmState {
  if (!strict) return { label: 'Record', enabled: true };
  if (!participants.length) return { label: 'Add who is in the room', enabled: false };
  const agreed = participants.filter((p) => p.agreed).length;
  if (agreed < participants.length) return { label: `${agreed} of ${participants.length} agreed`, enabled: false };
  return { label: 'Record', enabled: true };
}

/**
 * Whether the announcement screen comes up at all. It follows Settings > "Announce before
 * recording", except where everyone must agree: there the law needs the agreement (and the
 * held audio needs its release), so the screen stays whatever the toggle says.
 */
export function announcementRequired(announce: boolean, strict: boolean): boolean {
  return announce || strict;
}

// The strict rule promises that nothing is kept until they agree; that is only true while the
// backend is holding the audio in memory (see consentService.persistenceState). A recording that
// began without the hold (started from a notification, the backend refused it, or the region was
// changed on this screen) must not claim the guarantee.
const HOLD_WARNING =
  'This recording was already running before it could be held, so what it has captured so far is being saved.';

/** A line to add under the rule when the take is not really held; null when nothing needs saying. */
export function holdWarning(strict: boolean, held: boolean): string | null {
  return strict && !held ? HOLD_WARNING : null;
}

/** The regions the jurisdiction line cycles through. */
const CYCLE = ['DK', 'DE', 'FR'];
const REGION_NAMES: Record<string, string> = { DK: 'Denmark', DE: 'Germany', FR: 'France' };

/** The next region in the cycle Denmark, Germany, France; anything else starts at Denmark. */
export function nextRegion(region: string): string {
  const at = CYCLE.indexOf(region);
  return CYCLE[(at + 1) % CYCLE.length];
}

/** "Rules for Germany. Tap to change." */
export function jurisdictionLine(region: string): string {
  return `Rules for ${REGION_NAMES[region] ?? region}. Tap to change.`;
}

// PENDING LEGAL SIGN-OFF, like the announcements in consentWording.ts: the prototype's one-line
// rules for Denmark, Germany and France, quoted exactly; the fallbacks are drafts in the same voice.
const RULES: Record<string, string> = {
  DK: 'In Denmark you may record a conversation you take part in. Saying so is courtesy, not law.',
  DE: 'In Germany everyone has to agree first. Tap each person as they say yes.',
  FR: 'In France people must be told and able to object. Skjald keeps the record that you told them.',
};

/** The one-line rule under the announcement. */
export function ruleLine(region: string, strict: boolean): string {
  return (
    RULES[region] ??
    (strict
      ? 'Everyone has to agree first. Tap each person as they say yes.'
      : 'Tell people you are recording. Skjald keeps the record that you told them.')
  );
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
    wording: announcedText(wording),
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
