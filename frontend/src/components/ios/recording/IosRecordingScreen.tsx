'use client';

import React, { useEffect, useRef, useState } from 'react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useHeardLanguages } from '@/hooks/useHeardLanguages';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { activeInterruption } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { formatClock, RecordingFace, useRecordingClock } from './recordingUi';
import { IosConsentCard, IosInterruptionCard, IosRecordingNotes } from './IosRecordingOverlays';
import { IosProcessingView, processingNote } from './IosProcessingView';
import { closeInterruption, resumeAfterInterruption } from './useRecordingSessionBridge';
import { useConsentFlow } from './useConsentFlow';

/** How long "Marked at 12:41" shows before settling on the count. */
const MARK_FEEDBACK_MS = 1400;

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

/**
 * The iPhone recording screen (design prototype "Recording"): status, timer,
 * the languages heard, waveform, the latest line, Mark, and Pause · Stop ·
 * Notes. The announcement card rises over it at the start; a call or a low
 * battery brings up the interruption card. Once Stop is pressed it becomes
 * Processing while the recording is saved.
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
  const [justMarkedAt, setJustMarkedAt] = useState<number | null>(null);
  const markTimer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(markTimer.current), []);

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

  const mark = () => {
    recordingSession.mark(seconds);
    setJustMarkedAt(seconds);
    clearTimeout(markTimer.current);
    markTimer.current = setTimeout(() => setJustMarkedAt(null), MARK_FEEDBACK_MS);
  };

  const markLabel =
    justMarkedAt !== null
      ? `Marked at ${formatClock(justMarkedAt)}`
      : session.markers.length
        ? `${session.markers.length} marked`
        : 'Mark this moment';

  const running = isRecording && !isPaused;
  // A call outranks the battery warning, and neither shows over the announcement.
  const cause = session.consentPending ? null : activeInterruption(session);
  const stopAndKeep = () => {
    if (cause === 'call') closeInterruption();
    recordingSession.dismissBattery();
    stopRecording();
  };

  return (
    <div
      className="relative flex h-full w-full flex-1 animate-fade flex-col bg-paper motion-reduce:animate-none"
      style={{
        paddingTop: 'calc(env(safe-area-inset-top) + 24px)',
        paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)',
      }}
    >
      <RecordingFace
        variant="phone"
        seconds={seconds}
        running={running}
        paused={isPaused}
        languages={languages}
        latestLine={transcripts.length ? transcripts[transcripts.length - 1].text : ''}
        mark={{
          label: markLabel,
          justMarked: justMarkedAt !== null,
          hasMarkers: session.markers.length > 0,
          onMark: mark,
        }}
        transport={{
          onTogglePause: isPaused ? resumeRecording : pauseRecording,
          pauseDisabled: isPausing || isResuming || isStopping || session.interruptedAt !== null,
          onStop: stopRecording,
          stopDisabled: isStopping,
          noteCount: session.notes.length,
          notesOpen,
          onToggleNotes: () => setNotesOpen((open) => !open),
        }}
      />

      {notesOpen && (
        <IosRecordingNotes
          variant="sheet"
          seconds={seconds}
          notes={session.notes}
          onAdd={(text) => recordingSession.addNote(seconds, text)}
          onClose={() => setNotesOpen(false)}
        />
      )}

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

      <IosInterruptionCard
        cause={cause}
        seconds={seconds}
        mac={false}
        deviceName="iPhone"
        batteryLevel={session.lowBattery}
        onPrimary={cause === 'call' ? resumeAfterInterruption : recordingSession.dismissBattery}
        onStopAndKeep={stopAndKeep}
      />
    </div>
  );
}
