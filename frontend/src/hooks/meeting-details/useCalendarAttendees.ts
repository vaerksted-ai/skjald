import { useEffect, useState } from 'react';
import { invoke as invokeTauri } from '@tauri-apps/api/core';
import { CalendarAttendeeSuggestions } from '@/types';

// Best-effort calendar-attendee suggestions for a meeting's speaker badges,
// merged across whichever calendar providers (Google, Microsoft) are
// connected. A null result (not connected, legacy meeting, no matching
// event) just means there's nothing to suggest -- never surfaced as an error
// to the user.
export function useCalendarAttendees(meetingId: string) {
  const [suggestions, setSuggestions] = useState<CalendarAttendeeSuggestions | null>(null);

  useEffect(() => {
    let cancelled = false;
    setSuggestions(null);

    Promise.allSettled([
      invokeTauri<CalendarAttendeeSuggestions | null>('api_get_calendar_attendee_suggestions', { meetingId }),
      invokeTauri<CalendarAttendeeSuggestions | null>('api_get_microsoft_calendar_attendee_suggestions', { meetingId }),
    ]).then(([google, microsoft]) => {
      if (cancelled) return;

      if (google.status === 'rejected') {
        console.error('Failed to load Google Calendar attendee suggestions:', google.reason);
      }
      if (microsoft.status === 'rejected') {
        console.error('Failed to load Microsoft Calendar attendee suggestions:', microsoft.reason);
      }

      // Google takes precedence on the rare occasion both providers match
      // the same meeting window -- a simple, deterministic tie-break.
      const googleResult = google.status === 'fulfilled' ? google.value : null;
      const microsoftResult = microsoft.status === 'fulfilled' ? microsoft.value : null;
      setSuggestions(googleResult ?? microsoftResult ?? null);
    });

    return () => {
      cancelled = true;
    };
  }, [meetingId]);

  return { suggestions };
}
