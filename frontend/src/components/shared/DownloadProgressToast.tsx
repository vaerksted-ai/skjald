'use client';

import React, { useEffect, useState, useCallback } from 'react';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { X, Check, ArrowBigDownDash } from 'lucide-react';
import { getDownloadTotalMb } from '@/lib/onboarding-summary-model';
import type { ParakeetDownloadProgressEvent } from '@/lib/parakeet';

interface DownloadProgress {
  modelName: string;
  displayName: string;
  progress: number;
  downloadedMb: number;
  totalMb: number;
  speedMbps: number;
  status: 'downloading' | 'completed' | 'error' | 'cancelled';
  unitLabel?: string;
  error?: string;
}

/** What went wrong in words a person can act on. */
export function categorizeDownloadError(error: string): string {
  const lowerError = error.toLowerCase();

  if (lowerError.includes('network') ||
    lowerError.includes('connection') ||
    lowerError.includes('timeout') ||
    lowerError.includes('failed to start download')) {
    return 'Network error. Check your internet connection.';
  }

  if (lowerError.includes('status:') || lowerError.includes('http')) {
    return 'Server error. The download is temporarily unavailable.';
  }

  if (lowerError.includes('disk') ||
    lowerError.includes('write') ||
    lowerError.includes('file')) {
    return 'Storage error. Check the free space on this device.';
  }

  if (lowerError.includes('invalid') || lowerError.includes('validation')) {
    return 'The file did not verify. Please retry the download.';
  }

  // Fallback to original error
  return error;
}

// The card for one download: a glass sheet that floats over the page, a sunset bar on its track,
// pink for a failure and cyan once installed, and a 44 px dismiss.
function DownloadToastContent({
  download,
  onDismiss,
}: {
  download: DownloadProgress;
  onDismiss: () => void;
}) {
  const isComplete = download.status === 'completed';
  const hasError = download.status === 'error';
  const isCancelled = download.status === 'cancelled';
  const inProgress = !isComplete && !hasError && !isCancelled;
  const unitLabel = download.unitLabel ?? 'MB';
  const percent = Math.round(download.progress);

  return (
    <div
      role={hasError ? 'alert' : 'status'}
      className="glass-sheet flex w-full max-w-sm items-center gap-3 rounded-card py-2 pl-3 pr-1 shadow-sheet backdrop-blur-[40px]"
    >
      <span
        aria-hidden
        className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full border-[0.5px] border-glass-edge bg-glass ${
          hasError ? 'text-pink' : isComplete ? 'text-cyan' : 'text-ink-muted'
        }`}
      >
        {isComplete ? (
          <Check className="h-4 w-4" strokeWidth={2.4} />
        ) : hasError || isCancelled ? (
          <X className="h-4 w-4" strokeWidth={2.4} />
        ) : (
          <ArrowBigDownDash className="h-[18px] w-[18px]" strokeWidth={1.9} />
        )}
      </span>

      <div className="min-w-0 flex-1">
        <p className="truncate text-[0.875rem] font-semibold leading-tight text-fg">{download.displayName}</p>

        {hasError ? (
          <p className="mt-0.5 text-[0.7812rem] leading-[1.4] text-pink">{download.error || 'Download failed'}</p>
        ) : isComplete ? (
          <p className="mt-0.5 text-[0.7812rem] leading-[1.4] text-ink-muted">Download complete</p>
        ) : isCancelled ? (
          <p className="mt-0.5 text-[0.7812rem] leading-[1.4] text-ink-muted">Download cancelled</p>
        ) : (
          <>
            <div
              role="progressbar"
              aria-label={download.displayName}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent}
              className="mb-1.5 mt-1.5 h-[3px] overflow-hidden rounded-full bg-track"
            >
              <div
                className="h-[3px] rounded-full bg-sunset transition-[width] duration-300 ease-out"
                style={{ width: `${download.progress}%` }}
              />
            </div>
            <div className="flex items-center justify-between gap-2 font-mono text-eyebrow tabular-nums text-dim">
              <span>
                {download.downloadedMb.toFixed(1)} / {download.totalMb.toFixed(1)} {unitLabel}
              </span>
              <span className="flex items-center gap-2">
                {download.speedMbps > 0 && <span>{download.speedMbps.toFixed(1)} {unitLabel}/s</span>}
                <span className="font-semibold text-fg">{percent}%</span>
              </span>
            </div>
          </>
        )}
      </div>

      {inProgress && (
        <button
          type="button"
          onClick={onDismiss}
          aria-label="Hide this download"
          className="press flex h-11 w-11 shrink-0 items-center justify-center rounded-full text-ink-muted transition-colors hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <X aria-hidden className="h-4 w-4" strokeWidth={2} />
        </button>
      )}
    </div>
  );
}

// Hook to manage download progress toasts
export function useDownloadProgressToast() {
  const [downloads, setDownloads] = useState<Map<string, DownloadProgress>>(new Map());
  const [dismissedModels, setDismissedModels] = useState<Set<string>>(new Set());

  const updateDownload = useCallback((modelName: string, data: Partial<DownloadProgress>) => {
    setDownloads((prev) => {
      const updated = new Map(prev);
      const existing = updated.get(modelName) || {
        modelName,
        displayName: modelName,
        progress: 0,
        downloadedMb: 0,
        totalMb: 0,
        speedMbps: 0,
        status: 'downloading' as const,
      };

      updated.set(modelName, { ...existing, ...data });
      return updated;
    });
  }, []);

  const cleanupDownload = useCallback((modelName: string, delay: number = 4000) => {
    // Remove download from map after delay (allows toast to show and auto-dismiss)
    setTimeout(() => {
      setDownloads((prev) => {
        const updated = new Map(prev);
        updated.delete(modelName);
        return updated;
      });
    }, delay);
  }, []);

  const showDownloadToast = useCallback((download: DownloadProgress) => {
    const toastId = `download-${download.modelName}`;

    // Determine duration based on status
    const getDuration = () => {
      switch (download.status) {
        case 'completed': return 3000;      // 3 seconds
        case 'cancelled': return 5000;      // 5 seconds
        case 'error': return 10000;         // 10 seconds
        case 'downloading': return Infinity; // Manual dismiss only
      }
    };

    // Dismiss handler
    const dismissToast = () => {
      toast.dismiss(toastId);
      setDismissedModels(prev => {
        const next = new Set(prev);
        next.add(download.modelName);
        return next;
      });
    };

    toast.custom(
      () => (
        <DownloadToastContent
          download={download}
          onDismiss={dismissToast}
        />
      ),
      {
        position: 'top-right',
        id: toastId,
        duration: getDuration(),
      }
    );
  }, []);

  // Effect to handle toast visibility based on dismissed state
  useEffect(() => {
    downloads.forEach((download) => {
      // If model was dismissed and is still downloading, don't show it
      if (dismissedModels.has(download.modelName) && download.status === 'downloading') {
        return;
      }

      // If status changed to completed or error, we might want to show it even if dismissed previously
      // (Optional: remove from dismissed set if you want to force show completion)
      if (download.status === 'completed' || download.status === 'error') {
        if (dismissedModels.has(download.modelName)) {
          // Remove from dismissed so we can show the completion/error toast
          setDismissedModels(prev => {
            const next = new Set(prev);
            next.delete(download.modelName);
            return next;
          });
        }
      }

      showDownloadToast(download);
    });
  }, [downloads, dismissedModels, showDownloadToast]);

  // Listen to Parakeet download events
  useEffect(() => {
    const unlistenProgress = listen<ParakeetDownloadProgressEvent>(
      'parakeet-model-download-progress',
      (event) => {
        const { modelName, progress, downloaded_mb, total_mb, speed_mbps, status } = event.payload;
        const downloadData: DownloadProgress = {
          modelName,
          displayName: 'Speech model · Parakeet',
          progress,
          downloadedMb: downloaded_mb ?? 0,
          totalMb: total_mb ?? 670,
          speedMbps: speed_mbps ?? 0,
          status: status === 'cancelled'
            ? 'cancelled'
            : status === 'completed'
              ? 'completed'
              : 'downloading',
        };

        updateDownload(modelName, downloadData);
        if (downloadData.status === 'cancelled') {
          cleanupDownload(modelName, 6000);
        }
      }
    );

    const unlistenComplete = listen<{ modelName: string }>(
      'parakeet-model-download-complete',
      (event) => {
        const { modelName } = event.payload;
        const downloadData: DownloadProgress = {
          modelName,
          displayName: 'Speech model · Parakeet',
          progress: 100,
          downloadedMb: 670,
          totalMb: 670,
          speedMbps: 0,
          status: 'completed',
        };
        updateDownload(modelName, downloadData);
        // Clean up after 4 seconds (completion toast duration is 3s + 1s buffer)
        cleanupDownload(modelName, 4000);
      }
    );

    const unlistenError = listen<{ modelName: string; error: string }>(
      'parakeet-model-download-error',
      (event) => {
        const { modelName, error } = event.payload;
        const downloadData: DownloadProgress = {
          modelName,
          displayName: 'Speech model · Parakeet',
          progress: 0,
          downloadedMb: 0,
          totalMb: 670,
          speedMbps: 0,
          status: 'error',
          error: categorizeDownloadError(error),
        };
        updateDownload(modelName, downloadData);
        // Clean up after 11 seconds (error toast duration is 10s + 1s buffer)
        cleanupDownload(modelName, 11000);
      }
    );

    return () => {
      unlistenProgress.then((fn) => fn());
      unlistenComplete.then((fn) => fn());
      unlistenError.then((fn) => fn());
    };
  }, [updateDownload, cleanupDownload]);

  // Listen to Built-in AI summary model download events
  useEffect(() => {
    const unlisten = listen<{
      model: string;
      progress: number;
      downloaded_mb?: number;
      total_mb?: number;
      speed_mbps?: number;
      status: string;
      error?: string;
    }>('builtin-ai-download-progress', (event) => {
      const { model, progress, downloaded_mb, total_mb, speed_mbps, status, error } = event.payload;

      const downloadData: DownloadProgress = {
        modelName: model,
        displayName: `Language model · ${model}`,
        progress: progress ?? 0,
        downloadedMb: downloaded_mb ?? 0,
        totalMb: getDownloadTotalMb(total_mb, model),
        speedMbps: speed_mbps ?? 0,
        unitLabel: 'MiB',
        status: status === 'completed' || progress >= 100
          ? 'completed'
          : status === 'cancelled'
            ? 'cancelled'
            : status === 'error'
              ? 'error'
              : 'downloading',
        error: status === 'error' ? categorizeDownloadError(error || 'Download failed') : undefined,
      };

      updateDownload(model, downloadData);

      // Clean up finished downloads after delay to prevent endless toasts
      if (downloadData.status === 'completed') {
        cleanupDownload(model, 4000);  // 3s toast + 1s buffer
      } else if (downloadData.status === 'error') {
        cleanupDownload(model, 11000); // 10s toast + 1s buffer
      } else if (downloadData.status === 'cancelled') {
        cleanupDownload(model, 6000);  // 5s toast + 1s buffer
      }
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, [updateDownload, cleanupDownload]);

  return { downloads };
}

// Component to initialize download toast listeners at app level
export function DownloadProgressToastProvider() {
  useDownloadProgressToast();
  return null;
}
