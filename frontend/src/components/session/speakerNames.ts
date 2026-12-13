/**
 * Naming the speakers from the calendar invite (v5.1). The names are the attendees of the
 * event the meeting was recorded for, kept on this device with the meeting. They are offered
 * as one-tap names and never matched to a voice: nothing here says who a voice belongs to.
 * Free of React so the rules can be tested on their own.
 */

/** The fixed voice of the person recording (`speaker-me` in the database). */
export const ME_SPEAKER_ID = 'speaker-me';

/** At most this many suggestions are shown above the name field. */
export const MAX_NAME_SUGGESTIONS = 6;

/** Words that name the person recording, whatever the calendar or the app calls them. */
const OWN_NAMES = new Set(['you', 'me', 'myself', 'i']);

/** What erasure leaves where a removed person's name stood. */
const REMOVED_MARKER = '[removed]';

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/**
 * The attendees as names to offer: trimmed, without blanks, without a scrubbed entry, without
 * the person themself ("You" is never offered), and without repeats. Order is the invite's.
 */
export function inviteNames(attendees: readonly string[] | null | undefined): string[] {
  const kept: string[] = [];
  for (const raw of attendees ?? []) {
    const name = typeof raw === 'string' ? raw.trim() : '';
    if (!name || name.includes(REMOVED_MARKER) || OWN_NAMES.has(name.toLowerCase())) continue;
    if (kept.some((k) => same(k, name))) continue;
    kept.push(name);
  }
  return kept;
}

/** A voice as the "Who spoke" list holds it. */
export interface NamedVoice {
  id: string;
  name: string;
  named: boolean;
}

/**
 * The one-tap names for the voice being renamed: the invite's names that no other speaker in
 * this meeting has first, then those another speaker already has (choosing one of those merges
 * the two voices, so they come last). The voice's own current name counts as free. At most
 * `MAX_NAME_SUGGESTIONS`.
 */
export function nameSuggestions(
  attendees: readonly string[] | null | undefined,
  voices: readonly NamedVoice[],
  renamingId: string | null,
): string[] {
  const used = voices.filter((v) => v.named && v.id !== renamingId).map((v) => v.name);
  const names = inviteNames(attendees);
  const free = names.filter((n) => !used.some((u) => same(u, n)));
  const taken = names.filter((n) => used.some((u) => same(u, n)));
  return [...free, ...taken].slice(0, MAX_NAME_SUGGESTIONS);
}

/** The one question the Outcome tab may ask: "Is this {name}?" for one voice. */
export interface SpeakerGuess {
  voiceId: string;
  name: string;
}

/**
 * Honest auto-suggestion, only where it is nearly certain: the meeting has exactly two
 * speakers, one of them the person recording; the invite names exactly one other person; and
 * the other voice has no name yet. The answer is a question for the person, never applied by
 * itself, and nothing about the voice is claimed.
 *
 * `speakers` are the session's speakers (the recording person's voice is among them);
 * `voices` is the "Who spoke" list for the other ones.
 */
export function singleGuest(
  speakers: readonly { id: string; name: string }[],
  voices: readonly NamedVoice[],
  attendees: readonly string[] | null | undefined,
): SpeakerGuess | null {
  if (speakers.length !== 2 || speakers.filter((s) => s.id === ME_SPEAKER_ID).length !== 1) return null;
  const other = speakers.find((s) => s.id !== ME_SPEAKER_ID);
  const voice = other ? voices.find((v) => v.id === other.id) : undefined;
  if (!other || !voice || voice.named) return null;
  const guests = inviteNames(attendees);
  if (guests.length !== 1) return null;
  const name = guests[0];
  // Their name is already on a speaker here (the person recording, or a clash): nothing to ask.
  if (speakers.some((s) => same(s.name, name))) return null;
  return { voiceId: voice.id, name };
}

/** "Is this Mette?" and why it is being asked, in the app's voice. */
export function speakerGuessPrompt(guess: SpeakerGuess): { question: string; reason: string } {
  return {
    question: `Is this ${guess.name}?`,
    reason: `I heard two voices, and ${guess.name} is the only other person on the invite. I cannot tell from the voice, so I am asking.`,
  };
}

/**
 * The invite's names no voice carries yet. They stay on screen beside the voices, so a name that
 * was shown while the voices were still being found does not vanish when they arrive.
 */
export function unplacedInvitees(
  voices: readonly NamedVoice[],
  attendees: readonly string[] | null | undefined,
): string[] {
  return inviteNames(attendees).filter((n) => !voices.some((v) => v.named && same(v.name, n)));
}

/** "Which voice is {name}?" with the two voices to pick from. */
export interface WhichVoice<V extends NamedVoice = NamedVoice> {
  name: string;
  voices: V[];
}

/**
 * For a recording with no separate "me" track (in person, or one mixed track): exactly two voices,
 * neither named, and exactly one other person on the invite. Which voice is which cannot be told
 * from the audio, so the person is asked; nothing is named until they pick. `singleGuest` is the
 * case where the recording person's own voice is known and no question is needed.
 */
export function whichVoice<V extends NamedVoice>(
  voices: readonly V[],
  attendees: readonly string[] | null | undefined,
): WhichVoice<V> | null {
  if (voices.some((v) => v.id === ME_SPEAKER_ID)) return null;
  if (voices.length !== 2 || voices.some((v) => v.named)) return null;
  const guests = inviteNames(attendees);
  if (guests.length !== 1) return null;
  return { name: guests[0], voices: [...voices] };
}

/** More unnamed voices than this and a one-tap question is a lottery, so none is asked. */
export const MAX_QUESTION_VOICES = 5;

/**
 * Three or more speakers: the next invitee no voice carries yet, and the voices that still have no name
 * (the recording person's own voice never counts). Which voice is which cannot be told from the audio, so
 * the person is asked, one invitee at a time, and nothing is named until they tap. The last invitee left
 * for the last voice is asked the same way, so it is one more tap. `skip` holds names answered "Not now".
 * Null when there is nobody to ask about or fewer than two voices could be meant (a single guest and a
 * single voice with the person's own voice known is `singleGuest`).
 */
export function whichVoiceOf<V extends NamedVoice>(
  voices: readonly V[],
  attendees: readonly string[] | null | undefined,
  skip: readonly string[] = [],
): WhichVoice<V> | null {
  const open = voices.filter((v) => v.id !== ME_SPEAKER_ID && !v.named);
  if (open.length === 0 || open.length > MAX_QUESTION_VOICES) return null;
  const name = unplacedInvitees(voices, attendees).find((n) => !skip.some((s) => same(s, n)));
  return name ? { name, voices: open } : null;
}

// ---------------------------------------------------------------------------
// One list of people to pick from ("Who is this?")
// ---------------------------------------------------------------------------

/** Where a person in the picker comes from; also the order they are listed in. */
export type PersonKind = 'me' | 'meeting' | 'invite' | 'saved';

/** Someone a voice can be given to. `speakerId` is null when no voice of theirs is stored yet. */
export interface Person {
  name: string;
  speakerId: string | null;
  kind: PersonKind;
  /** The small grey line beside the name. */
  detail: string;
}

/** A voice as the picker reads it (a session's voices, or every saved voice). */
export interface PickerVoice extends NamedVoice {
  sessions?: number;
}

/** diarization's "Speaker 3" (letters too, for a phone's "Speaker A"). */
export const isPlaceholderName = (name: string) => /^Speaker [0-9A-Z]+$/.test(name.trim());

/**
 * The people a voice can be given to, one list, each name once: you first, then the other voices of
 * this meeting, then the invite, then everyone saved from other meetings. A name already stored as a
 * voice keeps that voice (so choosing it adds to their voice print instead of making a second one).
 * The voice being edited is left out, and so is its own name.
 */
export function buildPeople(args: {
  currentId: string | null;
  meetingVoices: readonly PickerVoice[];
  savedVoices: readonly PickerVoice[];
  attendees: readonly string[] | null | undefined;
  /** The name the person gave as their own. */
  myName: string | null;
  /** Their computer account's name, offered until they have given one. */
  suggestedMyName?: string | null;
}): Person[] {
  const { currentId, meetingVoices, savedVoices, attendees } = args;
  const myName = args.myName ?? (args.suggestedMyName?.trim() || null);
  const confirmed = args.myName !== null;
  const key = (n: string) => n.trim().toLowerCase();
  const seen = new Set<string>();
  const out: Person[] = [];
  const add = (p: Person) => {
    if (!p.name.trim() || seen.has(key(p.name))) return;
    seen.add(key(p.name));
    out.push(p);
  };

  const current = [...meetingVoices, ...savedVoices].find((v) => v.id === currentId);
  if (current?.named) seen.add(key(current.name));
  const usable = (v: PickerVoice) => v.id !== ME_SPEAKER_ID && v.id !== currentId;
  const saved = savedVoices.filter((v) => usable(v) && v.named && !isPlaceholderName(v.name));
  const stored = [...meetingVoices.filter((v) => usable(v) && v.named), ...saved];

  if (myName) {
    if (!(current?.named && same(current.name, myName))) {
      add({
        name: myName,
        speakerId: stored.find((v) => same(v.name, myName))?.id ?? null,
        kind: 'me',
        detail: confirmed ? 'You' : 'From this Mac',
      });
    }
  } else {
    add({ name: 'Me', speakerId: null, kind: 'me', detail: 'Add your name' });
  }
  for (const v of meetingVoices.filter(usable)) {
    add({ name: v.name, speakerId: v.id, kind: 'meeting', detail: 'In this meeting' });
  }
  for (const name of inviteNames(attendees)) {
    add({ name, speakerId: stored.find((v) => same(v.name, name))?.id ?? null, kind: 'invite', detail: 'On the invite' });
  }
  for (const v of saved) {
    add({ name: v.name, speakerId: v.id, kind: 'saved', detail: (v.sessions ?? 1) > 1 ? `${v.sessions} meetings` : 'Saved' });
  }
  return out;
}

/** The people whose name contains what was typed (all of them when nothing was). */
export function filterPeople(people: readonly Person[], query: string): Person[] {
  const q = query.trim().toLowerCase();
  return q ? people.filter((p) => p.name.toLowerCase().includes(q)) : [...people];
}

/** What choosing a person does. */
export type PickAction =
  | { type: 'assign'; knownId: string }
  | { type: 'merge'; name: string }
  | { type: 'name'; name: string }
  | { type: 'line'; speakerId: string }
  | { type: 'lineNamed'; name: string };

/**
 * Giving a voice (every line of it) or one line to `person`. A saved person's own voice takes the lines,
 * so there is one of them; a voice with no stored person is simply named. Null: it already is them.
 */
export function planPick(
  person: { name: string; speakerId: string | null },
  opts: { voiceId: string; everyLine: boolean },
): PickAction | null {
  if (person.speakerId === opts.voiceId) return null;
  if (!opts.everyLine) {
    return person.speakerId ? { type: 'line', speakerId: person.speakerId } : { type: 'lineNamed', name: person.name };
  }
  if (person.speakerId) {
    return isPlaceholderName(person.name)
      ? { type: 'merge', name: person.name }
      : { type: 'assign', knownId: person.speakerId };
  }
  return { type: 'name', name: person.name };
}
