'use client';

import React from 'react';
import { Pause, Play, Square, Upload } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { formatDuration } from '@/lib/utils';

/**
 * The iPhone shell's recording control, floating over the bottom of the screen.
 *
 * Idle (Home): the sunset Record pill and the glass import button, over a fade the
 * list scrolls under. While recording, on the screens that are not the recording
 * screen: a glass timer with pause and stop, so a recording can always be ended.
 * On desktop these controls live in the sidebar foot, which the phone shell drops.
 */
export function IosRecordBar() {
  const { openImportDialog } = useImportDialog();
  const { handleRecordingToggle } = useSidebar();
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { isPausing, isResuming, isStopping, isStartingRecording, pauseRecording, resumeRecording, stopRecording } =
    useGlobalRecordingControls();

  if (isRecording) {
    return (
      <div
        className="pointer-events-none absolute inset-x-[14px] z-20 flex justify-center"
        style={{ bottom: 'calc(env(safe-area-inset-bottom) + 28px)' }}
      >
        <div className="glass pointer-events-auto flex animate-rise items-center gap-3 py-1.5 pl-4 pr-1.5">
          <span className={`h-2 w-2 shrink-0 rounded-full ${isPaused ? 'bg-warning' : 'animate-blip bg-signal'}`} />
          <span className="font-mono text-[15px] tabular-nums text-fg">
            {formatDuration(Math.floor(activeDuration ?? 0))}
          </span>
          <button
            type="button"
            onClick={isPaused ? resumeRecording : pauseRecording}
            disabled={isPausing || isResuming || isStopping}
            aria-label={isPaused ? 'Resume recording' : 'Pause recording'}
            className="press flex h-11 w-11 items-center justify-center rounded-full text-fg transition-colors hover:bg-hover disabled:opacity-50"
          >
            {isPaused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
          </button>
          <button
            type="button"
            onClick={stopRecording}
            disabled={isStopping || isStartingRecording}
            aria-label="Stop recording"
            className="press flex h-11 w-11 items-center justify-center rounded-full bg-sunset text-on-sunset disabled:opacity-50"
          >
            <Square className="h-4 w-4" fill="currentColor" />
          </button>
        </div>
      </div>
    );
  }

  return (
    // The fade is the dock's own background: the list scrolls under it.
    <div
      className="scroll-edge-bottom pointer-events-none absolute inset-x-0 bottom-0 z-20 flex justify-center gap-2.5 px-6 pt-[50px]"
      style={{ paddingBottom: 'max(24px, calc(env(safe-area-inset-bottom) + 6px))' }}
    >
      <button
        type="button"
        onClick={handleRecordingToggle}
        aria-label="Record"
        className="pointer-events-auto flex h-[60px] animate-glow items-center justify-center gap-2.5 rounded-full bg-sunset px-9 text-[17px] font-semibold text-on-sunset transition-transform active:scale-[0.96]"
      >
        <span aria-hidden className="h-2.5 w-2.5 rounded-full bg-on-sunset" />
        <span>Record</span>
      </button>
      <button
        type="button"
        onClick={() => {
          Analytics.trackButtonClick('import', 'ios_home');
          openImportDialog();
        }}
        aria-label="Bring a recording"
        className="glass pointer-events-auto flex h-[60px] w-[60px] items-center justify-center text-cyan transition-colors hover:border-cyan"
      >
        <Upload aria-hidden className="h-5 w-5" strokeWidth={2} />
      </button>
    </div>
  );
}
