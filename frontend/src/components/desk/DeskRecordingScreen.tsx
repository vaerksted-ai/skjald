'use client';

import React, { useState } from 'react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useHeardLanguages } from '@/hooks/useHeardLanguages';
import { CLOUD_RECORDING_LINE } from '@/lib/cloudState';
import { useCloudMode } from '@/services/cloudService';
import { useMeetingLanguage, useProcessingWhere, useRecordingHealth } from '@/hooks/useRecordingHealth';
import { deviceWordNow } from '@/hooks/usePlatform';
import { useRouter } from 'next/navigation';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { DeskSavingView } from './DeskSavingView';
import { activeInterruption } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { RecordingFace, useBluetoothPlaybackNotice, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { IosConsentView, IosInterruptionNotice, IosRecordingNotes } from '@/components/ios/recording/IosRecordingOverlays';
import { closeInterruption, resumeAfterInterruption } from '@/components/ios/recording/useRecordingSessionBridge';
import { RecordingHealthNotice } from '@/components/ios/recording/RecordingHealthNotice';
import { CallAudioControl } from '@/components/ios/recording/CallAudioControl';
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
  const { transcripts } = useTranscripts();
  const { selectedLanguage } = useConfig();
  const { isPausing, isResuming, isStopping, pauseRecording, resumeRecording, stopRecording, discardRecording } =
    useGlobalRecordingControls();
  const drain = useTranscriptionDrain();
  const session = useRecordingSession();
  const consent = useConsentFlow(discardRecording);
  const [meetingLanguage, setMeetingLanguage] = useMeetingLanguage(isRecording);
  const languages = useHeardLanguages(transcripts, selectedLanguage);
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const kind = useDeskKind();

  const router = useRouter();
  const cloudMode = useCloudMode();
  const where = useProcessingWhere(`on this ${deviceWordNow()}`);
  const health = useRecordingHealth({
    isRecording,
    seconds,
    transcripts,
    device: deviceWordNow(),
    batteryLevel: session.lowBattery,
  });
  const [notesOpen, setNotesOpen] = useState(false);
  const playbackNotice = useBluetoothPlaybackNotice(isRecording);

  // After Stop: a screen about finishing, not a frozen recording screen.
  if (SAVING_STATES.has(status)) {
    return <DeskSavingView seconds={seconds} drain={drain} />;
  }

  const running = isRecording && !isPaused;
  // A call outranks the battery warning.
  const cause = activeInterruption(session);
  const stopAndKeep = () => {
    if (cause === 'call') closeInterruption();
    recordingSession.dismissBattery();
    stopRecording();
  };

  // The announcement takes the whole screen; until it is known whether there is one, a blank page.
  if (session.consentPending) {
    return (
      <div className="relative min-h-0 flex-1 bg-page">
        {consent.open && consent.wording && (
          <IosConsentView
            wording={consent.wording}
            region={consent.region}
            strict={consent.strict}
            held={consent.held}
            ready={consent.ready}
            onConfirm={consent.confirm}
            onDiscard={consent.discard}
            onCycleRegion={consent.cycleRegion}
          />
        )}
      </div>
    );
  }

  return (
    <div className="relative min-h-0 flex-1">
      <RecordingFace
        variant="desk"
        seconds={seconds}
        running={running}
        paused={isPaused}
        interrupted={session.interruptedAt !== null}
        languages={languages}
        language={{ choice: meetingLanguage, onChange: setMeetingLanguage, where }}
        latestLine={cloudMode ? CLOUD_RECORDING_LINE : transcripts.length ? transcripts[transcripts.length - 1].text : ''}
        playbackNotice={playbackNotice}
        callAudio={<CallAudioControl recording={isRecording} phone={false} />}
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
          cause ? (
          <IosInterruptionNotice
            cause={cause}
            seconds={seconds}
            mac={kind === 'mac'}
            deviceName={DEVICE_NAME[kind]}
            batteryLevel={session.lowBattery}
            onPrimary={cause === 'call' ? resumeAfterInterruption : recordingSession.dismissBattery}
          />
          ) : (
            <RecordingHealthNotice
              notice={health.notice}
              onPrimary={() => {
                if (!health.notice) return;
                health.dismiss(health.notice.kind);
                if (health.notice.kind === 'storage') router.push('/settings');
              }}
              onSecondary={() => {
                if (!health.notice) return;
                health.dismiss(health.notice.kind);
                if (health.notice.kind === 'long') stopAndKeep();
              }}
            />
          )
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
    </div>
  );
}
