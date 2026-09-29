import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import Analytics from '@/lib/analytics';

interface DiarizationComplete {
  meeting_id: string;
  speaker_count: number;
}

interface DiarizationError {
  meeting_id: string;
  error: string;
}

interface UseRerunDiarizationArgs {
  meetingId?: string;
  onComplete?: () => void;
}

// Re-runs speaker diarization against a meeting's saved audio via the
// existing `start_diarization` command (normally only fired once,
// automatically, right after a live recording stops). Exposed here as a
// manual retry -- e.g. after a Retranscribe wipes speaker_id off every
// transcript row (retranscription and diarization are independent, one-shot
// operations; retranscription doesn't re-run diarization for you).
export function useRerunDiarization({ meetingId, onComplete }: UseRerunDiarizationArgs) {
  const [isProcessing, setIsProcessing] = useState(false);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  useEffect(() => {
    if (!meetingId) return;

    const unlisteners: UnlistenFn[] = [];
    let cleanedUp = false;

    const setupListeners = async () => {
      const unlistenComplete = await listen<DiarizationComplete>('diarization-complete', (event) => {
        if (event.payload.meeting_id !== meetingId) return;
        setIsProcessing(false);
        toast.success(`Speaker diarization complete! ${event.payload.speaker_count} speaker(s) found.`);
        onCompleteRef.current?.();
      });
      if (cleanedUp) {
        unlistenComplete();
        return;
      }
      unlisteners.push(unlistenComplete);

      const unlistenError = await listen<DiarizationError>('diarization-error', (event) => {
        if (event.payload.meeting_id !== meetingId) return;
        setIsProcessing(false);
        toast.error(`Speaker diarization failed: ${event.payload.error}`);
      });
      if (cleanedUp) {
        unlistenError();
        unlisteners.forEach((u) => u());
        return;
      }
      unlisteners.push(unlistenError);
    };

    setupListeners();

    return () => {
      cleanedUp = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [meetingId]);

  const rerun = async () => {
    if (!meetingId || isProcessing) return;

    setIsProcessing(true);
    Analytics.trackButtonClick('rerun_diarization', 'meeting_details');

    try {
      await invoke('start_diarization', { meetingId });
    } catch (err: any) {
      setIsProcessing(false);
      const message = typeof err === 'string' ? err : (err?.message || String(err));
      toast.error(`Failed to start speaker diarization: ${message}`);
    }
  };

  return { isProcessing, rerun };
}
