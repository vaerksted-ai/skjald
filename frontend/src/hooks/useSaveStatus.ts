import { useEffect, useRef, useState } from 'react';

const SAVED_INDICATOR_DURATION_MS = 3000;

export type SaveStatus = 'idle' | 'saving' | 'unsaved' | 'saved';

/**
 * Derives a save-status indicator from raw dirty/saving flags.
 * Stays 'idle' (nothing to show) until the first save happens, and
 * automatically drops 'saved' back to 'idle' after a few seconds.
 */
export function useSaveStatus(isDirty: boolean, isSaving: boolean): SaveStatus {
  const [justSaved, setJustSaved] = useState(false);
  const wasSavingRef = useRef(false);
  const timeoutRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    if (wasSavingRef.current && !isSaving && !isDirty) {
      setJustSaved(true);
      clearTimeout(timeoutRef.current);
      timeoutRef.current = setTimeout(() => setJustSaved(false), SAVED_INDICATOR_DURATION_MS);
    }
    wasSavingRef.current = isSaving;
  }, [isSaving, isDirty]);

  useEffect(() => {
    if (isDirty) {
      setJustSaved(false);
      clearTimeout(timeoutRef.current);
    }
  }, [isDirty]);

  useEffect(() => () => clearTimeout(timeoutRef.current), []);

  if (isSaving) return 'saving';
  if (isDirty) return 'unsaved';
  if (justSaved) return 'saved';
  return 'idle';
}
