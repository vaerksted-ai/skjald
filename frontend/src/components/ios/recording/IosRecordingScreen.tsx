'use client';

import React, { useState } from 'react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useHeardLanguages } from '@/hooks/useHeardLanguages';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { activeInterruption } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { RecordingFace, useBluetoothPlaybackNotice, useRecordingClock } from './recordingUi';
import { IosConsentCard, IosInterruptionNotice, IosRecordingNotes } from './IosRecordingOverlays';
import { IosProcessingView, processingNote } from './IosProcessingView';
import { closeInterruption, resumeAfterInterruption } from './useRecordingSessionBridge';
import { useConsentFlow } from './useConsentFlow';

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

/**
 * The iPhone recording screen (design handoff v5, "Recording"): the sunset ground, the
 * counter, the wave you tap to mark, and Pause · Done · Notes. The announcement card rises
 * over it at the start; a call or a low battery shows the inline notice. Once Done is pressed
 * it becomes Processing while the recording is saved.
 */
export function IosRecordingScreen() {
  const { status, isRecording, isPaused, activeDuration } = useRecordingState();
  const { transcripts, meetingTitle } = useTranscripts();
  const { selectedLanguage } = useConfig();
  const { isPausing, isResuming, isStopping, pauseRecording, resumeRecording, stopRecording, discardRecording } =
    useGlobalRecordingControls();
  const drain = useTranscriptionDrain();
  const session = useRecordingSession();
  const consent = useConsentFlow(discardRecording);
  const languages = useHeardLanguages(transcripts, selectedLanguage);
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);

  const [notesOpen, setNotesOpen] = useState(false);
  const playbackNotice = useBluetoothPlaybackNotice(isRecording);

  if (SAVING_STATES.has(status)) {
    return (
      <IosProcessingView
        savedSeconds={seconds}
        title={meetingTitle || 'New session'}
        steps={[
          {
            label: 'Transcribed on device',
            meta: drain.active && drain.completed !== null && drain.total > 0 ? `${drain.completed} of ${drain.total}` : undefined,
            state: 'busy',
          },
          {
            label: 'Writing the outcome',
            meta: `${session.markers.length} ${session.markers.length === 1 ? 'marker' : 'markers'}`,
            state: 'wait',
          },
          { label: 'Ready to send', meta: 'waits for you', state: 'wait' },
        ]}
        note={processingNote(seconds * (120 / (48 * 60)))}
        secondaryAction={
          drain.active && drain.total > 0 && !drain.skipping
            ? { label: 'Skip transcription', onClick: drain.skip }
            : undefined
        }
      />
    );
  }

  const running = isRecording && !isPaused;
  // A call outranks the battery warning, and neither shows over the announcement.
  const cause = session.consentPending ? null : activeInterruption(session);
  const stopAndKeep = () => {
    if (cause === 'call') closeInterruption();
    recordingSession.dismissBattery();
    stopRecording();
  };

  return (
    <div className="relative h-full w-full flex-1">
      <RecordingFace
        variant="phone"
        seconds={seconds}
        running={running}
        paused={isPaused}
        interrupted={session.interruptedAt !== null}
        languages={languages}
        latestLine={transcripts.length ? transcripts[transcripts.length - 1].text : ''}
        markers={session.markers}
        onMark={() => recordingSession.mark(seconds)}
        playbackNotice={playbackNotice}
        transport={{
          onTogglePause: isPaused ? resumeRecording : pauseRecording,
          pauseDisabled: isPausing || isResuming || isStopping || session.interruptedAt !== null,
          onDone: stopAndKeep,
          doneDisabled: isStopping,
          noteCount: session.notes.length,
          notesOpen,
          onToggleNotes: () => setNotesOpen((open) => !open),
        }}
        notice={
          <IosInterruptionNotice
            cause={cause}
            seconds={seconds}
            mac={false}
            deviceName="iPhone"
            batteryLevel={session.lowBattery}
            onPrimary={cause === 'call' ? resumeAfterInterruption : recordingSession.dismissBattery}
          />
        }
      >
        {notesOpen && (
          <IosRecordingNotes
            seconds={seconds}
            notes={session.notes}
            onAdd={(text) => recordingSession.addNote(seconds, text)}
            onClose={() => setNotesOpen(false)}
          />
        )}
      </RecordingFace>

      {consent.wording && (
        <IosConsentCard
          open={consent.open}
          seconds={seconds}
          wording={consent.wording}
          strict={consent.strict}
          held={consent.held}
          onConfirm={consent.confirm}
          onDiscard={consent.discard}
        />
      )}
    </div>
  );
}
