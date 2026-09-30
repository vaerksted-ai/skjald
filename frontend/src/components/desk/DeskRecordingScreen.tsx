'use client';

import React, { useState } from 'react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useHeardLanguages } from '@/hooks/useHeardLanguages';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { DeskSavingView } from './DeskSavingView';
import { activeInterruption } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { RecordingFace, useBluetoothPlaybackNotice, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { IosConsentCard, IosInterruptionNotice, IosRecordingNotes } from '@/components/ios/recording/IosRecordingOverlays';
import { closeInterruption, resumeAfterInterruption } from '@/components/ios/recording/useRecordingSessionBridge';
import { useConsentFlow } from '@/components/ios/recording/useConsentFlow';
import { useDeskKind } from './deskUi';

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

const DEVICE_NAME = { mac: 'Mac', ipad: 'iPad', other: 'computer' } as const;

/**
 * Recording in the iPad/Mac detail pane (design handoff v5): the same sunset screen as the
 * phone with the 132 px counter, taking over the pane while the sidebar stays. ⌘M marks a
 * moment from anywhere (the shell does it; the pin shows here). The announcement card is
 * centred over the pane.
 */
export function DeskRecordingScreen() {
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
  const kind = useDeskKind();

  const [notesOpen, setNotesOpen] = useState(false);
  const playbackNotice = useBluetoothPlaybackNotice(isRecording);

  // After Stop: a screen about finishing, not a frozen recording screen.
  if (SAVING_STATES.has(status)) {
    return (
      <DeskSavingView
        status={status}
        title={meetingTitle || 'New session'}
        seconds={seconds}
        markers={session.markers}
        notes={session.notes}
        transcripts={transcripts}
        drain={drain}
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
    <div className="relative min-h-0 flex-1">
      <RecordingFace
        variant="desk"
        seconds={seconds}
        running={running}
        paused={isPaused}
        interrupted={session.interruptedAt !== null}
        languages={languages}
        latestLine={transcripts.length ? transcripts[transcripts.length - 1].text : ''}
        markers={session.markers}
        onMark={() => {
          if (isRecording) recordingSession.mark(seconds);
        }}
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
            mac={kind === 'mac'}
            deviceName={DEVICE_NAME[kind]}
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
