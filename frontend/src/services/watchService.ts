import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { NO_WATCH, type CardPerson, type WatchSettings, type WatchStatus } from '@/lib/watch';

/** The next calendar event, for the watch complication ("10:00 Design review"). */
export interface WatchNextMeeting {
  title: string;
  startMs: number;
  place?: string;
}

/**
 * Apple Watch, through the core (`watch_capture.rs`). Off iOS `status` reports nothing paired and
 * the rest are harmless no-ops, so callers need not check the platform.
 */
export const watchService = {
  status: (): Promise<WatchStatus> => invoke<WatchStatus>('watch_status').catch(() => NO_WATCH),

  getSettings: () => invoke<WatchSettings>('get_watch_settings'),

  /** Saves both switches and sends them to the watch at once. */
  setSettings: (settings: WatchSettings) => invoke<WatchSettings>('set_watch_settings', { settings }),

  /**
   * Passes on what only the webview knows: the announcement wording for the region (the watch
   * shows it under "Tell the room") and the next calendar event. Safe to call often.
   */
  sync: (state: { announceLine?: string; nextMeeting?: WatchNextMeeting | null }) =>
    invoke('watch_sync_state', {
      announceLine: state.announceLine ?? null,
      nextMeeting: state.nextMeeting ?? null,
      clearNextMeeting: state.nextMeeting === null,
    }).catch((e) => console.warn('[watch] sync failed:', e)),

  /** "n of m agreed" on the watch. Call on every change of the participant card the watch asked for. */
  consentProgress: (requestId: string, participants: readonly CardPerson[], wording?: string) =>
    invoke('watch_consent_progress', { requestId, participants, wording: wording ?? null }).catch((e) =>
      console.warn('[watch] consent progress failed:', e),
    ),

  /** The watch asks for the participant card (strict jurisdictions). */
  onConsentRequested: (handler: (requestId: string) => void): Promise<UnlistenFn> =>
    listen<{ requestId: string }>('watch-consent-requested', (e) => handler(e.payload.requestId)),

  onConsentCancelled: (handler: (requestId: string) => void): Promise<UnlistenFn> =>
    listen<{ requestId: string }>('watch-consent-cancelled', (e) => handler(e.payload.requestId)),

  /** "Open on iPhone" on the watch: open this session. */
  onOpenSession: (handler: (meetingId: string) => void): Promise<UnlistenFn> =>
    listen<{ meetingId: string }>('watch-open-session', (e) => handler(e.payload.meetingId)),

  /** A watch recording finished importing and is a session now. */
  onImported: (handler: (meetingId: string) => void): Promise<UnlistenFn> =>
    listen<{ meetingId: string }>('watch-session-imported', (e) => handler(e.payload.meetingId)),
};
