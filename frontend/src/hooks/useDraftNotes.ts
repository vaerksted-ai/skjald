import { useCallback } from 'react';

export interface DraftNotesData {
  markdown?: string;
}

/**
 * Draft notes taken during an active recording. The notes editor that used to feed this was
 * removed with the pre-v2 meeting page, so there is nothing to read back: the recording-stop
 * flow still asks, and gets "no notes".
 */
export function useDraftNotes() {
  const getDraftNotes = useCallback(async (): Promise<DraftNotesData | null> => null, []);

  return { getDraftNotes };
}
