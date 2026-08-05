'use client';

import { useTranscripts } from '@/contexts/TranscriptContext';

// Glanceable single-line readout of the most recent transcript segment, shown under the
// active-recording timer. Not a replacement for the full transcript panel (still reachable
// via MeetingOptionsMenu's "View/Hide Transcript" toggle).
export function LatestTranscriptLine() {
  const { transcripts } = useTranscripts();
  const latest = transcripts[transcripts.length - 1];

  return (
    <p className="max-w-xl px-6 text-center font-serif text-xl italic leading-snug text-foreground/80 line-clamp-2">
      {latest ? latest.text : 'Listening…'}
    </p>
  );
}
