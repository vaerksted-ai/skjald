/**
 * What the v2 recording screen collects beside the audio, while there is no
 * meeting row yet: the consent record, markers, typed notes and gaps. Lives for
 * one recording; useRecordingStop writes it with `api_save_recording_extras`
 * once the meeting is saved.
 */
import { useSyncExternalStore } from 'react';

export interface ConsentRecord {
  /** RFC3339. */
  announcedAt: string;
  region: string;
  language: string;
  wording: string;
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

export interface RecordingSessionState {
  /** True until the consent card is confirmed (or the take discarded). */
  consentPending: boolean;
  consent: ConsentRecord | null;
  markers: number[];
  notes: TypedNote[];
  gaps: Gap[];
  /** Set while a phone call holds the microphone: when it started (seconds in). */
  interruptedAt: number | null;
}

const EMPTY: RecordingSessionState = {
  consentPending: false,
  consent: null,
  markers: [],
  notes: [],
  gaps: [],
  interruptedAt: null,
};

let state: RecordingSessionState = EMPTY;
const listeners = new Set<() => void>();

function set(patch: Partial<RecordingSessionState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}

export const recordingSession = {
  get: () => state,
  /** A new recording: the consent card shows first. */
  begin: () => set({ ...EMPTY, consentPending: true }),
  confirmConsent: (record: ConsentRecord) => set({ consentPending: false, consent: record }),
  mark: (t: number) => set({ markers: [...state.markers, t] }),
  addNote: (t: number, text: string) => {
    const trimmed = text.trim();
    if (trimmed) set({ notes: [...state.notes, { t, text: trimmed }] });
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
  reset: () => set(EMPTY),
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
