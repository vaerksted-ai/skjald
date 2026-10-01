'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import Analytics from '@/lib/analytics';
import { recordingPreferencesService } from '@/services/recordingPreferencesService';
import { SwitchRow } from '../rows';

/**
 * "Save audio recordings": off keeps only the transcript and metadata of a recording. It has
 * no row in the v4 design, so the Recording page keeps it under "Audio files" instead of
 * dropping a setting that is real.
 */
export function SaveAudioRow() {
  const [autoSave, setAutoSave] = useState<boolean | null>(null);

  useEffect(() => {
    recordingPreferencesService
      .get()
      .then((prefs) => setAutoSave(prefs.auto_save))
      .catch((error) => console.error('Failed to load recording preferences:', error));
  }, []);

  const change = async (enabled: boolean) => {
    const previous = autoSave;
    setAutoSave(enabled);
    try {
      await recordingPreferencesService.update({ auto_save: enabled });
      Analytics.track('auto_save_recording_toggled', { enabled: enabled.toString() }).catch(() => {});
    } catch (error) {
      console.error('Failed to save recording preferences:', error);
      setAutoSave(previous);
      toast.error('Could not save this setting', { description: error instanceof Error ? error.message : String(error) });
    }
  };

  return (
    <SwitchRow
      title="Save audio recordings"
      description="Automatically save audio files when recording stops"
      checked={autoSave ?? true}
      onCheckedChange={change}
      disabled={autoSave === null}
    />
  );
}
