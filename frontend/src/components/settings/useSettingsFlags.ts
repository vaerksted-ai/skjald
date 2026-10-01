'use client';

import { useEffect, useMemo, useState } from 'react';
import { showWatchSection } from '@/lib/watch';
import { watchService } from '@/services/watchService';
import { SETTINGS_FLAGS, type SettingsFlags } from './model';

/**
 * The static flags plus what only the runtime knows: Apple Watch shows only while a watch is
 * paired (off iOS `watch_status` reports nothing paired, so it never shows there).
 */
export function useSettingsFlags(): SettingsFlags {
  const [paired, setPaired] = useState(false);
  useEffect(() => {
    let cancelled = false;
    watchService.status().then((status) => !cancelled && setPaired(showWatchSection(status)));
    return () => {
      cancelled = true;
    };
  }, []);
  return useMemo(() => ({ ...SETTINGS_FLAGS, appleWatch: paired }), [paired]);
}
