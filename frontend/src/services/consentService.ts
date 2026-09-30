import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { attendeesForMoment } from '@/lib/consentFlow';
import { consentWordingFor, deviceRegion } from '@/lib/consentWording';
import { recordingSession } from '@/lib/recordingSession';
import { calendarService } from './calendarService';
import { microsoftCalendarService } from './microsoftCalendarService';

/** Where you record (Settings › Recording › "Where you record") and what that asks of the announcement. */
export interface ConsentSettings {
  /** ISO country code: "DK", "DE", "FR"… */
  region: string;
  /** Everyone must agree before anything is kept (Germany). */
  strict: boolean;
  /** The announcement's language ("da", "de", "fr"). */
  language: string;
  /** Set by the user, or worked out from the device's locale. */
  source: 'user' | 'detected';
}

/** `recording_persistence_state`: whether the backend is keeping the take in memory until consent. */
export interface PersistenceState {
  held: boolean;
  state: 'held' | 'released' | 'discarded' | 'overflowed';
  bufferedSeconds: number;
  capSeconds: number;
}

/** Emitted once when held audio reaches its memory cap and is dropped; the take must end. */
const HOLD_OVERFLOW_EVENT = 'recording-persistence-hold-overflow';

/**
 * From the webview's locale. The backend's own guess at a country is unreliable in a GUI
 * app, so a `detected` setting is replaced by this; it is also what applies when the backend
 * cannot answer. Germany is the one country that asks everyone to agree (as in consent.rs).
 */
function localeSettings(): ConsentSettings | null {
  const region = deviceRegion();
  if (!region) return null;
  return { region, strict: region === 'DE', language: consentWordingFor(region).language, source: 'detected' };
}

/**
 * Consent settings and the "nothing is kept until everyone agrees" hold
 * (frontend/src-tauri/src/audio/persistence_gate.rs). Failures are logged, never
 * thrown into a recording, except where the caller must react.
 */
export const consentService = {
  /**
   * The cached setting, or the backend's (with a country it only guessed replaced by the
   * locale's). A failing backend is not cached, so the next call asks again.
   */
  getSettings: async (options: { refresh?: boolean } = {}): Promise<ConsentSettings> => {
    const cached = recordingSession.get().consentSettings;
    if (cached && !options.refresh) return cached;
    try {
      const reported = await invoke<ConsentSettings>('api_get_consent_settings');
      const settings = (reported.source === 'detected' && localeSettings()) || reported;
      recordingSession.setConsentSettings(settings);
      return settings;
    } catch (error) {
      console.warn('[consent] settings unavailable, using the device locale:', error);
      return localeSettings() ?? { region: 'DK', strict: false, language: 'da', source: 'detected' };
    }
  },

  /** Settings › "Announce before recording". On unless the user switched it off. */
  getAnnounce: async (): Promise<boolean> => {
    try {
      return await invoke<boolean>('api_get_announce_before_recording');
    } catch (error) {
      console.warn('[consent] announce setting unavailable, announcing:', error);
      return true;
    }
  },

  setAnnounce: (enabled: boolean): Promise<boolean> =>
    invoke<boolean>('api_set_announce_before_recording', { enabled }),

  /** Sets where you record; resolves to the settings that now apply. */
  setRegion: async (region: string): Promise<ConsentSettings> => {
    await invoke('api_set_consent_settings', { region });
    return consentService.getSettings({ refresh: true });
  },

  /**
   * Before a recording starts where everyone must agree: the backend keeps the audio in
   * memory, and the frontend its own writes, until the announcement is confirmed. The backend
   * clears the arming itself at the next start. Never throws: a hold that could not be armed
   * is reported by `isHeld` and by the announcement card.
   */
  armHoldForStart: async (): Promise<void> => {
    try {
      const { strict } = await consentService.getSettings({ refresh: true });
      if (!strict) return;
      await invoke('recording_arm_persistence_hold', { armed: true });
      recordingSession.holdForConsent(true);
    } catch (error) {
      console.warn('[consent] could not arm the persistence hold:', error);
    }
  },

  /** The start failed: nothing is being held. */
  disarmHold: () => recordingSession.holdForConsent(false),

  /** Whether the running recording is really held. False when the state cannot be read. */
  isHeld: async (): Promise<boolean> => {
    try {
      return (await invoke<PersistenceState>('recording_persistence_state')).held;
    } catch (error) {
      console.warn('[consent] persistence state unavailable:', error);
      return false;
    }
  },

  /** Everyone agreed: writes what was held. Rejects if some of it could not be saved. */
  releaseHold: () => invoke<number>('recording_release_persistence_hold'),

  /** The take is thrown away: drops what was held. Stop the recording afterwards. */
  discardHeld: () =>
    invoke<void>('recording_discard_held').catch((error) =>
      console.warn('[consent] discard of held audio failed:', error),
    ),

  /**
   * A take that ends before everyone agreed (tray, shortcut): drops what the backend and the
   * frontend held, and removes the recording folder the backend already made.
   */
  abandonHeldTake: async (): Promise<void> => {
    await consentService.discardHeld();
    const folderPath = sessionStorage.getItem('last_recording_folder_path');
    sessionStorage.removeItem('last_recording_folder_path');
    sessionStorage.removeItem('indexeddb_current_meeting_id');
    recordingSession.reset();
    if (folderPath) {
      await invoke('api_discard_recording_folder', { folderPath }).catch((error) =>
        console.warn('[consent] could not remove the discarded recording:', error),
      );
    }
  },

  onHoldOverflow: (handler: () => void): Promise<UnlistenFn> => listen(HOLD_OVERFLOW_EVENT, () => handler()),

  /** Who is invited to the meeting being recorded now, from the connected calendars (empty if none). */
  expectedParticipants: async (now: Date = new Date()): Promise<string[]> => {
    const settled = await Promise.allSettled([
      calendarService.getUpcomingEvents(20),
      microsoftCalendarService.getUpcomingEvents(20),
    ]);
    const events = settled.flatMap((r) => (r.status === 'fulfilled' && Array.isArray(r.value) ? r.value : []));
    return attendeesForMoment(events, now);
  },
};
