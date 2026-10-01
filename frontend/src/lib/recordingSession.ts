/**
 * What the v2 recording screen collects beside the audio, while there is no
 * meeting row yet: the consent record, markers, typed notes and gaps. Lives for
 * one recording; useRecordingStop writes it with `api_save_recording_extras`
 * once the meeting is saved.
 */
import { useSyncExternalStore } from 'react';
import { addParticipant, removeParticipant, seedParticipants, toggleParticipant } from './consentFlow';
import type { ConsentSettings } from '@/services/consentService';
import type { EventSource } from './reminderRecordTarget';

export interface ConsentParticipant {
  name: string;
  agreed: boolean;
}

export interface ConsentRecord {
  /** RFC3339. */
  announcedAt: string;
  region: string;
  language: string;
  wording: string;
  /** Everyone had to agree (Germany). */
  strict: boolean;
  /** Who was in the room and whether they agreed; empty where agreement is not asked for. */
  participants: ConsentParticipant[];
}

export interface TypedNote {
  /** Seconds into the recording. */
  t: number;
  text: string;
}

export interface Gap {
  t: number;
  duration: number;
  reason: 'call';
}

/** The calendar event a recording was started for (a reminder's Record, the Home "Today" row). */
export interface CalendarEventRef {
  id: string;
  source: EventSource;
}

export interface RecordingSessionState {
  /** The calendar event this take is for, if it was started from one. The core persists the link. */
  calendarEvent: CalendarEventRef | null;
  /** That event's other attendees, to pre-fill the consent screen's list. */
  calendarAttendees: string[];
  /** True until the consent card is confirmed (or the take discarded). */
  consentPending: boolean;
  consent: ConsentRecord | null;
  /** The people the announcement card asks about while it is up (only where everyone must agree). */
  participants: ConsentParticipant[];
  /** Where you record, as the backend last said. Outlives a recording: it is a setting, not a take. */
  consentSettings: ConsentSettings | null;
  markers: number[];
  notes: TypedNote[];
  gaps: Gap[];
  /** Set while a phone call holds the microphone: when it started (seconds in). */
  interruptedAt: number | null;
  /** Battery level 0..1 while the low-battery warning is up (the recording carries on). */
  lowBattery: number | null;
  /**
   * The take is being held until everyone agrees: the backend keeps its audio in memory
   * (armed before the start) and the frontend keeps its own writes back too (`whenConsentAllows`).
   * Cleared by confirming, and by the end of the take.
   */
  heldForConsent: boolean;
}

const EMPTY: RecordingSessionState = {
  calendarEvent: null,
  calendarAttendees: [],
  consentPending: false,
  consent: null,
  participants: [],
  consentSettings: null,
  markers: [],
  notes: [],
  gaps: [],
  interruptedAt: null,
  lowBattery: null,
  heldForConsent: false,
};

let state: RecordingSessionState = EMPTY;
const listeners = new Set<() => void>();

function set(patch: Partial<RecordingSessionState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}

/** A blank take that keeps the cached setting. */
const fresh = (): RecordingSessionState => ({ ...EMPTY, consentSettings: state.consentSettings });

type HeldWrite = () => unknown;
/** Frontend writes (crash-recovery copies) waiting for consent, oldest first. */
let heldWrites: HeldWrite[] = [];
/** Every write runs after the one before it, so a transcript never lands before its meeting. */
let writeChain: Promise<void> = Promise.resolve();

/**
 * Runs a write to disk now - or, while the take is held until everyone agrees, once they have.
 * A take that is discarded first never writes it. Writes run one after another; a failing one is logged.
 */
export function whenConsentAllows(write: HeldWrite): void {
  if (state.heldForConsent) heldWrites.push(write);
  else runWrites([write]);
}

function runWrites(writes: HeldWrite[]): void {
  writeChain = writeChain.then(async () => {
    for (const write of writes) {
      try {
        await write();
      } catch (error) {
        console.warn('[recording] a write failed:', error);
      }
    }
  });
}

/**
 * Where a marker or note goes the moment it is made, so a crash keeps it (the native side journals
 * it beside the audio and merges it on save). Registered by recordingService; failures are its own.
 */
interface Journal {
  marker: (t: number) => void;
  note: (t: number, text: string) => void;
}
let journal: Journal | null = null;

export const recordingSession = {
  get: () => state,
  /** Set once by recordingService. */
  setJournal: (next: Journal | null) => {
    journal = next;
  },
  /** A new recording: the consent card shows first. */
  begin: () =>
    set({
      ...fresh(),
      consentPending: true,
      heldForConsent: state.heldForConsent,
      // Set by the start, before the backend says it began.
      calendarEvent: state.calendarEvent,
      calendarAttendees: state.calendarAttendees,
    }),
  /** The take being started is for this calendar event (null: not for one). Set before the start. */
  setCalendarEvent: (calendarEvent: CalendarEventRef | null, attendees: string[] = []) =>
    set({ calendarEvent, calendarAttendees: attendees }),
  /** Set before a recording starts where everyone must agree (see consentService.armHoldForStart). */
  holdForConsent: (held: boolean) => set({ heldForConsent: held }),
  setConsentSettings: (consentSettings: ConsentSettings) => set({ consentSettings }),
  addParticipant: (name: string) => set({ participants: addParticipant(state.participants, name) }),
  removeParticipant: (name: string) => set({ participants: removeParticipant(state.participants, name) }),
  toggleParticipant: (name: string) => set({ participants: toggleParticipant(state.participants, name) }),
  /** The rules changed under them: everyone is asked again. */
  clearAgreements: () => set({ participants: state.participants.map((p) => ({ ...p, agreed: false })) }),
  /** Fills the list from the calendar invite, unless someone was already added by hand. */
  seedParticipants: (names: string[]) => {
    const next = seedParticipants(state.participants, names);
    if (next !== state.participants) set({ participants: next });
  },
  /** Everyone agreed: the take is kept, and what was held back is written. */
  confirmConsent: (record: ConsentRecord) => {
    set({ consentPending: false, consent: record, participants: [], heldForConsent: false });
    runWrites(heldWrites.splice(0));
  },
  /**
   * The announcement is switched off (Settings > Announce before recording) and nobody has to agree:
   * the take is kept as it is and no consent record is written.
   */
  skipConsent: () => set({ consentPending: false, consent: null, participants: [], heldForConsent: false }),
  mark: (t: number) => {
    set({ markers: [...state.markers, t] });
    journal?.marker(t);
  },
  addNote: (t: number, text: string) => {
    const trimmed = text.trim();
    if (!trimmed) return;
    set({ notes: [...state.notes, { t, text: trimmed }] });
    journal?.note(t, trimmed);
  },
  interrupted: (t: number) => {
    if (state.interruptedAt === null) set({ interruptedAt: t });
  },
  /** Closes an interruption, writing it as a gap in the transcript. */
  resumed: (wallClockSecondsLost: number) => {
    if (state.interruptedAt === null) return;
    const gap: Gap = { t: state.interruptedAt, duration: Math.max(0, wallClockSecondsLost), reason: 'call' };
    set({ interruptedAt: null, gaps: [...state.gaps, gap] });
  },
  batteryLow: (level: number) => set({ lowBattery: level }),
  dismissBattery: () => set({ lowBattery: null }),
  /** The take is over. What was held back for consent is dropped, unwritten. */
  reset: () => {
    heldWrites = [];
    set(fresh());
  },
  /** The payload for `api_save_recording_extras`, or null if nothing was collected. */
  toExtras: () => {
    const { consent, markers, notes, gaps } = state;
    if (!consent && !markers.length && !notes.length && !gaps.length) return null;
    return { consent, markers: markers.map((t) => ({ t })), notes, gaps };
  },
  subscribe: (l: () => void) => {
    listeners.add(l);
    return () => listeners.delete(l);
  },
};

export function useRecordingSession(): RecordingSessionState {
  return useSyncExternalStore(recordingSession.subscribe, recordingSession.get, () => EMPTY);
}
