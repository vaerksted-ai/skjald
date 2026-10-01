'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useImportJob } from '@/contexts/ImportJobContext';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { isOpenablePath, nextOpenedAction, openedWaitNotice } from '@/lib/openedFile';

/**
 * Receives a file another app sent to Skjald (Open in / Share on iOS, Open With or a Dock drop
 * on the Mac) and opens the import sheet on it. The core keeps the last path until taken, so a
 * cold launch (the event fired before this listened) works like a warm one. While a recording
 * is running, or an import (one at a time), the file waits and the sheet opens afterwards.
 */
export function OpenedFileHandler() {
  const { openImportDialog } = useImportDialog();
  const { isProcessing: importing } = useImportJob();
  const { isRecording, isStopping, isStartingRecording } = useRecordingState();
  const recording = isRecording || isStopping || isStartingRecording;
  const [queued, setQueued] = useState<string | null>(null);
  const noticeFor = useRef<string | null>(null);

  const take = useCallback(async () => {
    try {
      const path = await invoke<string | null>('import_take_pending_file');
      if (!path) return;
      if (!isOpenablePath(path)) {
        invoke('import_discard_inbox_file', { path }).catch(() => {});
        toast.error('Skjald cannot read that file', { description: 'Send an audio or video recording, or a text transcript.' });
        return;
      }
      setQueued((previous) => {
        if (previous && previous !== path) invoke('import_discard_inbox_file', { path: previous }).catch(() => {});
        return path;
      });
    } catch {
      // Not running in the app shell (browser dev): nothing can be sent.
    }
  }, []);

  useEffect(() => {
    take();
    const opened = listen('import-file-opened', () => void take());
    const rejected = listen('import-file-rejected', () =>
      toast.error('Skjald could not take that file', { description: 'Send an audio or video recording, or a text transcript.' }),
    );
    return () => {
      opened.then((fn) => fn()).catch(() => {});
      rejected.then((fn) => fn()).catch(() => {});
    };
  }, [take]);

  useEffect(() => {
    if (!queued) return;
    const action = nextOpenedAction({ path: queued, recording, importing });
    if (action === 'open') {
      openImportDialog(queued);
      setQueued(null);
      noticeFor.current = null;
    } else if (action === 'wait' && noticeFor.current !== queued) {
      noticeFor.current = queued;
      const line = openedWaitNotice({ recording, importing });
      if (line) toast.info(line);
    }
  }, [queued, recording, importing, openImportDialog]);

  return null;
}
