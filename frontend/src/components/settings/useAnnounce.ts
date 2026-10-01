'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { consentService } from '@/services/consentService';

/** One switch, two places (the list's row and the General page): the second hears the first. */
const CHANGED = 'skjald:announce-changed';

/**
 * Settings > "Announce before recording". `null` until the core has answered, so the switch
 * shows disabled instead of a guess. A failed write puts the switch back and says so.
 */
export function useAnnounce(): { announce: boolean | null; setAnnounce: (next: boolean) => Promise<void> } {
  const [announce, setValue] = useState<boolean | null>(null);

  useEffect(() => {
    let cancelled = false;
    consentService.getAnnounce().then((value) => !cancelled && setValue(value));
    const onChanged = (e: Event) => setValue((e as CustomEvent<boolean>).detail);
    window.addEventListener(CHANGED, onChanged);
    return () => {
      cancelled = true;
      window.removeEventListener(CHANGED, onChanged);
    };
  }, []);

  const setAnnounce = useCallback(async (next: boolean) => {
    setValue(next);
    try {
      const saved = await consentService.setAnnounce(next);
      setValue(saved);
      window.dispatchEvent(new CustomEvent(CHANGED, { detail: saved }));
    } catch (error) {
      console.error('Failed to save the announce setting:', error);
      setValue(!next);
      toast.error('Could not change the announcement');
    }
  }, []);

  return { announce, setAnnounce };
}
