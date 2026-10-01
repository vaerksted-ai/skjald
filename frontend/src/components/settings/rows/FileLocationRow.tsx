'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { usePlatform } from '@/hooks/usePlatform';
import { openFolderLabel } from '@/lib/recordingSettings';
import { recordingPreferencesService } from '@/services/recordingPreferencesService';
import { PathRow } from '../rows';
import { useSettingsNav } from '../nav';

/**
 * Where recordings and sessions are stored, with a button to show the folder on desktop
 * (prototype `privacy`, "Where files live"). There is no "Change": the folder picker command
 * (`select_recording_folder`) is not implemented in the core. iPhone and iPad show the path
 * only, because an app cannot open its own container in Files.
 */
export function FileLocationRow({ className }: { className?: string }) {
  const { device } = useSettingsNav();
  const platform = usePlatform();
  const [path, setPath] = useState('');

  useEffect(() => {
    let cancelled = false;
    recordingPreferencesService
      .get()
      .then((prefs) => prefs.save_folder || recordingPreferencesService.defaultFolder())
      .catch(() => recordingPreferencesService.defaultFolder())
      .then((folder) => {
        if (!cancelled) setPath(folder);
      })
      .catch((error) => console.error('Failed to find the recordings folder:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  const label = openFolderLabel(device, platform);
  const open = () => {
    recordingPreferencesService.openFolder().catch((error) => {
      console.error('Failed to open the recordings folder:', error);
      toast.error('Could not open the folder', { description: error instanceof Error ? error.message : String(error) });
    });
  };

  return (
    <PathRow
      title="Where files live"
      path={path}
      actions={label ? [{ label, onClick: open }] : undefined}
      className={className}
    />
  );
}
