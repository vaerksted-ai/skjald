import { useEffect, useRef } from 'react';
import { CalendarAttendeeSuggestions } from '@/types';

// Mirrors the fixed "Me" pseudo-speaker id (database/repositories/speaker.rs::ME_SPEAKER_ID).
const ME_SPEAKER_ID = 'speaker-me';

// Matches the auto-generated label diarization assigns to a never-renamed
// cluster (audio/diarization.rs::label_and_persist_clusters -- `format!("Speaker {}", n)`).
const GENERIC_SPEAKER_NAME = /^Speaker \d+$/;

interface UseAutoApplyCalendarNamesArgs {
  speakers: [string, string][];
  suggestions: CalendarAttendeeSuggestions | null;
  onRenameSpeaker: (speakerId: string, newName: string) => void;
}

// Auto-applies calendar-derived names in the two cases where there's no real
// ambiguity to ask the user about:
//  - "Me" always refers to the local user, so the calendar event's own
//    self-attendee entry can label it directly.
//  - A single external speaker cluster with a single external attendee has
//    only one possible pairing.
// Anything less certain (multiple attendees and/or multiple speakers) is left
// for the manual "suggest name from calendar" picker instead of guessing.
// Only ever applied to a still-generic name, and only once per speaker per
// mount, so it never clobbers a name the user picked or typed themselves.
export function useAutoApplyCalendarNames({
  speakers,
  suggestions,
  onRenameSpeaker,
}: UseAutoApplyCalendarNamesArgs) {
  const appliedRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (!suggestions) {
      return;
    }

    const meSpeaker = speakers.find(([id]) => id === ME_SPEAKER_ID);
    if (
      suggestions.self_attendee &&
      meSpeaker &&
      meSpeaker[1] === 'Me' &&
      !appliedRef.current.has(ME_SPEAKER_ID)
    ) {
      appliedRef.current.add(ME_SPEAKER_ID);
      onRenameSpeaker(ME_SPEAKER_ID, suggestions.self_attendee.name);
    }

    const otherSpeakers = speakers.filter(([id]) => id !== ME_SPEAKER_ID);
    if (suggestions.attendees.length === 1 && otherSpeakers.length === 1) {
      const [speakerId, name] = otherSpeakers[0];
      if (GENERIC_SPEAKER_NAME.test(name) && !appliedRef.current.has(speakerId)) {
        appliedRef.current.add(speakerId);
        onRenameSpeaker(speakerId, suggestions.attendees[0].name);
      }
    }
  }, [speakers, suggestions, onRenameSpeaker]);
}
