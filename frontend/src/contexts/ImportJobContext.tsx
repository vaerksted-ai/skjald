'use client';

import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { ImportResult, UseImportAudioReturn, useImportAudio } from '@/hooks/useImportAudio';
import { isIOSPhoneNow } from '@/hooks/usePlatform';
import { sessionService } from '@/services/sessionService';
import { importDoneLine, importPercent, importStageLabel } from '@/lib/importJob';

/** The import that is running, for the progress row at the top of Home. */
export interface ImportJob {
  name: string;
  /** Current step, said in words. */
  step: string;
  percent: number;
}

type ImportArgs = Parameters<UseImportAudioReturn['startImport']>;

interface ImportJobValue extends Omit<UseImportAudioReturn, 'startImport'> {
  /** Non-null while an import runs, even after the sheet that started it has closed. */
  job: ImportJob | null;
  /** "{name} is written up." after the last import finished; cleared after a while. */
  doneLine: string | null;
  /** Starts the import under `name` (shown in the progress row). */
  begin: (...args: ImportArgs) => Promise<void>;
  cancelJob: () => Promise<void>;
  clearDone: () => void;
}

const ImportJobContext = createContext<ImportJobValue | null>(null);

export function useImportJob(): ImportJobValue {
  const ctx = useContext(ImportJobContext);
  if (!ctx) throw new Error('useImportJob must be used within ImportJobProvider');
  return ctx;
}

/** How long the "is written up" line stays at the top of Home. */
const DONE_LINE_MS = 20_000;

/**
 * Owns the one import pipeline. Import no longer blocks (design handoff v5.1): the
 * sheet closes on Start, this keeps listening, writes the outcome in the background
 * and leaves a line behind. Lives above the shells so progress survives the sheet.
 */
export function ImportJobProvider({ children }: { children: React.ReactNode }) {
  const { refetchMeetings } = useSidebar();
  const { isAutoSummary } = useConfig();
  const [name, setName] = useState('');
  const [doneLine, setDoneLine] = useState<string | null>(null);
  const nameRef = useRef('');
  const autoRef = useRef(isAutoSummary);
  autoRef.current = isAutoSummary;
  const doneTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const showDone = useCallback((line: string) => {
    setDoneLine(line);
    if (doneTimer.current) clearTimeout(doneTimer.current);
    doneTimer.current = setTimeout(() => setDoneLine(null), DONE_LINE_MS);
  }, []);
  useEffect(() => () => void (doneTimer.current && clearTimeout(doneTimer.current)), []);

  const handleComplete = useCallback(
    async (result: ImportResult) => {
      const label = nameRef.current || result.title;
      refetchMeetings();
      // The iPhone always writes the outcome; iPad and Mac follow Settings > auto-summary.
      const writes = isIOSPhoneNow() || autoRef.current;
      if (!writes) {
        showDone(importDoneLine(label, false));
        return;
      }
      try {
        await sessionService.writeOutcome(result.meeting_id);
        showDone(importDoneLine(label, true));
      } catch (e) {
        toast.error('The outcome could not be written', {
          description: e instanceof Error ? e.message : String(e),
        });
        showDone(importDoneLine(label, false));
      }
      refetchMeetings();
    },
    [refetchMeetings, showDone],
  );

  const handleError = useCallback((error: string) => {
    toast.error('Import failed', { description: error });
  }, []);

  const audio = useImportAudio({ onComplete: handleComplete, onError: handleError });
  const { startImport, cancelImport, isProcessing, progress } = audio;

  const begin = useCallback(
    async (...args: ImportArgs) => {
      nameRef.current = args[1];
      setName(args[1]);
      setDoneLine(null);
      await startImport(...args);
    },
    [startImport],
  );

  const cancelJob = useCallback(async () => {
    await cancelImport();
    toast.info('Import cancelled');
  }, [cancelImport]);

  const job = useMemo<ImportJob | null>(
    () =>
      isProcessing
        ? { name, step: importStageLabel(progress?.stage), percent: importPercent(progress?.progress_percentage) }
        : null,
    [isProcessing, name, progress],
  );

  const value: ImportJobValue = {
    ...audio,
    job,
    doneLine,
    begin,
    cancelJob,
    clearDone: () => setDoneLine(null),
  };

  return <ImportJobContext.Provider value={value}>{children}</ImportJobContext.Provider>;
}
