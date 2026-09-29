'use client';

import React from 'react';
import { Pause, Play, Square } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { formatDuration } from '@/lib/utils';

/**
 * The iPhone shell's recording control, floating over the bottom of the screen.
 *
 * On desktop these controls live in the sidebar footer, which the phone shell drops -
 * so this is the only way to start, pause or stop a recording on iOS.
 */
export function IosRecordBar() {
  const { handleRecordingToggle } = useSidebar();
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { isPausing, isResuming, isStopping, isStartingRecording, pauseRecording, resumeRecording, stopRecording } =
    useGlobalRecordingControls();

  return (
    <div
      className="pointer-events-none absolute inset-x-0 bottom-0 z-20 flex justify-center bg-gradient-to-t from-background via-background/90 to-transparent px-5 pt-8"
      style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 20px)' }}
    >
      {isRecording ? (
        <div className="pointer-events-auto flex items-center gap-3 rounded-full border border-border bg-card/90 py-2 pl-4 pr-2 shadow-lg backdrop-blur-xl">
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              isPaused ? 'bg-warning' : 'animate-pulse bg-destructive'
            }`}
          />
          <span className="mono-label !text-[13px] tabular-nums text-foreground">
            {formatDuration(Math.floor(activeDuration ?? 0))}
          </span>
          <button
            type="button"
            onClick={isPaused ? resumeRecording : pauseRecording}
            disabled={isPausing || isResuming || isStopping}
            aria-label={isPaused ? 'Resume recording' : 'Pause recording'}
            className="flex h-10 w-10 items-center justify-center rounded-full text-foreground transition-colors active:bg-muted disabled:opacity-50"
          >
            {isPaused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
          </button>
          <button
            type="button"
            onClick={stopRecording}
            disabled={isStopping || isStartingRecording}
            aria-label="Stop recording"
            className="flex h-10 w-10 items-center justify-center rounded-full bg-destructive text-destructive-foreground transition-transform active:scale-95 disabled:opacity-50"
          >
            <Square className="h-4 w-4" fill="currentColor" />
          </button>
        </div>
      ) : (
        <button
          type="button"
          onClick={handleRecordingToggle}
          className="pointer-events-auto flex h-[58px] items-center justify-center gap-3 rounded-full bg-primary px-8 text-[16.5px] font-semibold tracking-[-0.01em] text-primary-foreground shadow-[0_12px_34px_rgba(17,17,16,0.26)] transition-transform active:scale-[0.97]"
        >
          <span className="h-2.5 w-2.5 rounded-full bg-destructive" />
          <span>Record</span>
        </button>
      )}
    </div>
  );
}
