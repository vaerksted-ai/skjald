import { useEffect, useState } from 'react';
import { invoke as invokeTauri } from '@tauri-apps/api/core';
import { CalendarAttendeeSuggestions } from '@/types';

// Best-effort calendar-attendee suggestions for a meeting's speaker badges.
// A null result (not connected, legacy meeting, no matching event) just means
// there's nothing to suggest -- never surfaced as an error to the user.
export function useCalendarAttendees(meetingId: string) {
  const [suggestions, setSuggestions] = useState<CalendarAttendeeSuggestions | null>(null);

  useEffect(() => {
    let cancelled = false;
    setSuggestions(null);

    invokeTauri<CalendarAttendeeSuggestions | null>('api_get_calendar_attendee_suggestions', { meetingId })
      .then(result => {
        if (!cancelled) {
          setSuggestions(result);
        }
      })
      .catch(error => {
        console.error('Failed to load calendar attendee suggestions:', error);
      });

    return () => {
      cancelled = true;
    };
  }, [meetingId]);

  return { suggestions };
}
