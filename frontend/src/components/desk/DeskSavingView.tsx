'use client';

import React from 'react';
import { formatClock } from '@/components/ios/recording/recordingUi';
import { Reels, ReelsAction } from '@/components/processing/Reels';
import type { TranscriptionDrain } from '@/hooks/useTranscriptionDrain';

/**
 * After Done on iPad/Mac, until the session exists: the same reels the session gets once it is
 * saved (design handoff v5), while the last of the audio is transcribed. The meeting is only
 * saved once that is done; the route then moves to /processing for the session itself.
 */
export function DeskSavingView({ seconds, drain }: { seconds: number; drain: TranscriptionDrain }) {
  return (
    <Reels large line={0} length={formatClock(seconds)}>
      {drain.active && !drain.skipping && (
        <ReelsAction
          label="Skip the rest"
          onClick={drain.skip}
          hint="The recording is kept; transcribe it again from the session later."
        />
      )}
    </Reels>
  );
}
