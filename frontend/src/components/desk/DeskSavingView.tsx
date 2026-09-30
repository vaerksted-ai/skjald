'use client';

import React from 'react';
import { RecordingStatus } from '@/contexts/RecordingStateContext';
import type { TranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { formatDrainEta } from '@/components/TranscriptDrainStatus';
import { deviceWordNow } from '@/hooks/usePlatform';
import type { Transcript } from '@/types';
import type { TypedNote } from '@/lib/recordingSession';
import { IosProcessingView, processingNote } from '@/components/ios/recording/IosProcessingView';
import type { ProcessingStep } from '@/lib/processing';

/** Seconds of outcome-writing per second of audio, before the session (and its own estimate) exists. */
const ESTIMATE_PER_SECOND = 120 / (48 * 60);

/**
 * After Stop on iPad/Mac, until the session exists: the same Processing screen
 * the session gets once it is saved (design handoff v4), with the transcription
 * of the last of the audio as its first step. The meeting is only saved once
 * that is done; the route then moves to /processing for the session itself.
 */
export function DeskSavingView({
  status,
  title,
  seconds,
  markers,
  notes,
  transcripts,
  drain,
}: {
  status: RecordingStatus;
  title: string;
  seconds: number;
  markers: number[];
  notes: TypedNote[];
  transcripts: Transcript[];
  drain: TranscriptionDrain;
}) {
  const transcribing = status === RecordingStatus.STOPPING || status === RecordingStatus.PROCESSING_TRANSCRIPTS;
  const device = deviceWordNow();

  const progress = [
    drain.completed !== null && drain.total > 0 ? `${Math.min(drain.completed, drain.total)} of ${drain.total}` : null,
    drain.etaSeconds !== null ? formatDrainEta(drain.etaSeconds) : null,
  ]
    .filter(Boolean)
    .join(' · ');
  const lines = transcripts.filter((t) => t.text.trim()).length;

  const steps: ProcessingStep[] = [
    {
      label: `Transcribed on this ${device}`,
      meta: transcribing ? progress || (lines ? `${lines} ${lines === 1 ? 'line' : 'lines'}` : undefined) : undefined,
      state: transcribing ? 'busy' : 'done',
    },
    {
      label: 'Writing the outcome',
      meta: `${markers.length} ${markers.length === 1 ? 'marker' : 'markers'} · ${notes.length} ${
        notes.length === 1 ? 'note' : 'notes'
      }`,
      state: 'wait',
    },
    { label: 'Ready to send', meta: 'waits for you', state: 'wait' },
  ];

  return (
    <IosProcessingView
      savedSeconds={seconds}
      title={title}
      steps={steps}
      note={
        drain.skipping
          ? 'Skipping the rest of the transcription — saving the session.'
          : processingNote(seconds * ESTIMATE_PER_SECOND)
      }
      secondaryAction={
        drain.active && !drain.skipping
          ? {
              label: 'Skip the rest',
              onClick: drain.skip,
              hint: 'The recording is kept; transcribe it again from the session later.',
            }
          : undefined
      }
    />
  );
}
