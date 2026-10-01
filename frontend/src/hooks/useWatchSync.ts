'use client';

import { useEffect } from 'react';
import { consentWordingFor } from '@/lib/consentWording';
import { nextMeetingOf } from '@/lib/watch';
import { fetchUpcomingEvents } from '@/services/calendarEvents';
import { consentService } from '@/services/consentService';
import { watchService } from '@/services/watchService';

/**
 * Keeps the watch's two webview-only facts current: the announcement line it shows under "Tell
 * the room" (the region's wording, pending legal sign-off like the phone's own) and the next
 * meeting for the complication. Runs on mount, every ten minutes and when the app comes to the
 * front; does nothing where no watch is paired. Mount once, high in the app.
 */
export function useWatchSync() {
  useEffect(() => {
    let cancelled = false;
    const sync = async () => {
      const status = await watchService.status();
      if (cancelled || !status.paired) return;
      const [settings, events] = await Promise.all([
        consentService.getSettings().catch(() => null),
        fetchUpcomingEvents(10),
      ]);
      if (cancelled) return;
      const next = nextMeetingOf(events, Date.now());
      await watchService.sync({
        announceLine: settings ? consentWordingFor(settings.region).text : undefined,
        nextMeeting: next ? { title: next.title, startMs: next.startMs, place: next.place } : null,
      });
    };
    void sync();
    const timer = window.setInterval(() => void sync(), 10 * 60_000);
    const onVisible = () => document.visibilityState === 'visible' && void sync();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, []);
}
