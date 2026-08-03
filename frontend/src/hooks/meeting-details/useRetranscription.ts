import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import Analytics from '@/lib/analytics';

export interface RetranscriptionProgress {
  meeting_id: string;
  stage: string;
  progress_percentage: number;
  message: string;
}

interface RetranscriptionResult {
  meeting_id: string;
  segments_count: number;
  duration_seconds: number;
  language: string | null;
}

interface RetranscriptionErrorPayload {
  meeting_id: string;
  error: string;
}

interface StartOptions {
  language: string | null;
  model?: string | null;
  provider?: string | null;
}

interface UseRetranscriptionArgs {
  meetingId?: string;
  meetingFolderPath?: string | null;
  onComplete?: () => void;
}

// Runs retranscription as a background task instead of a blocking modal: callers kick it
// off with `start()` and can immediately go back to using the app. Progress/completion/error
// are surfaced via `isProcessing`/`progress`/`error` for a small status indicator (e.g. in a
// header) rather than a dialog that has to stay open and mounted for the duration of the job.
export function useRetranscription({ meetingId, meetingFolderPath, onComplete }: UseRetranscriptionArgs) {
  const [isProcessing, setIsProcessing] = useState(false);
  const [progress, setProgress] = useState<RetranscriptionProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  useEffect(() => {
    if (!meetingId) return;

    const unlisteners: UnlistenFn[] = [];
    let cleanedUp = false;

    const setupListeners = async () => {
      const unlistenProgress = await listen<RetranscriptionProgress>('retranscription-progress', (event) => {
        if (event.payload.meeting_id !== meetingId) return;
        setProgress(event.payload);
      });
      if (cleanedUp) {
        unlistenProgress();
        return;
      }
      unlisteners.push(unlistenProgress);

      const unlistenComplete = await listen<RetranscriptionResult>('retranscription-complete', async (event) => {
        if (event.payload.meeting_id !== meetingId) return;
        await Analytics.track('enhance_transcript_completed', {
          success: 'true',
          duration_seconds: event.payload.duration_seconds.toString(),
          segments_count: event.payload.segments_count.toString(),
        });
        setIsProcessing(false);
        setProgress(null);
        toast.success(`Retranscription complete! ${event.payload.segments_count} segments created.`);
        onCompleteRef.current?.();
      });
      if (cleanedUp) {
        unlistenComplete();
        unlisteners.forEach((u) => u());
        return;
      }
      unlisteners.push(unlistenComplete);

      const unlistenError = await listen<RetranscriptionErrorPayload>('retranscription-error', async (event) => {
        if (event.payload.meeting_id !== meetingId) return;
        await Analytics.trackError('enhance_transcript_failed', event.payload.error);
        setIsProcessing(false);
        setProgress(null);
        setError(event.payload.error);
        toast.error(`Retranscription failed: ${event.payload.error}`);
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

  // Returns whether the job was accepted, so callers (e.g. a dialog) know whether it's safe
  // to close/reset their own UI right away.
  const start = useCallback(
    async ({ language, model = null, provider = null }: StartOptions): Promise<boolean> => {
      if (!meetingId || !meetingFolderPath) {
        toast.error('Meeting folder path not available');
        return false;
      }
      if (isProcessing) {
        toast.error('A retranscription is already in progress');
        return false;
      }

      setIsProcessing(true);
      setError(null);
      setProgress(null);

      try {
        await Analytics.track('enhance_transcript_started', {
          language: language ?? 'auto',
          model_provider: provider || '',
          model_name: model || '',
        });

        await invoke('start_retranscription_command', {
          meetingId,
          meetingFolderPath,
          language,
          model,
          provider,
        });
        return true;
      } catch (err: any) {
        setIsProcessing(false);
        const message = typeof err === 'string' ? err : (err?.message || String(err));
        setError(message);
        toast.error(`Failed to start retranscription: ${message}`);
        await Analytics.trackError('enhance_transcript_failed', message);
        return false;
      }
    },
    [meetingId, meetingFolderPath, isProcessing]
  );

  const cancel = useCallback(async () => {
    if (!isProcessing) return;
    try {
      await invoke('cancel_retranscription_command');
      setIsProcessing(false);
      setProgress(null);
      toast.info('Retranscription cancelled');
    } catch (err) {
      console.error('Failed to cancel retranscription:', err);
    }
  }, [isProcessing]);

  return { isProcessing, progress, error, start, cancel };
}
