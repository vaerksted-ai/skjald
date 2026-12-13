'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { callAudioRowState } from '@/lib/recordingSettings';
import { useCallAudioSupported } from '@/hooks/useCallAudio';
import { touchCallAudioDescription } from '@/lib/callAudio';
import { permissionService, type CallAudioPermission } from '@/services/permissionService';
import { ButtonRow, ValueRow } from '../rows';
import { settingsFeature } from '../model';
import { useSettingsNav } from '../nav';

const OTHER_SIDE = 'Everything your Mac plays, not one app. This includes the other side of Zoom, Meet or Teams calls.';

/**
 * "Call audio" (prototype `recording`). On a Mac it is real: "Recorded" only while macOS lets
 * Skjald record system audio, otherwise a button to ask (never asked) or to open System
 * Settings (refused). That permission is macOS's "System Audio Recording", not Screen
 * Recording: the call is captured with a Core Audio tap. It is read again whenever the window
 * regains focus, because the answer is given in another window. Windows and Linux need no
 * permission, so the row is not there. iPhone and iPad say why the other side cannot be recorded, or, in a build with the call-audio
 * broadcast extension, how to record it.
 */
export function CallAudioRow() {
  const { device } = useSettingsNav();
  const broadcast = useCallAudioSupported();
  if (settingsFeature('callAudioUnavailable', device)) {
    return <ValueRow title="Call audio" description={touchCallAudioDescription(device === 'ipad' ? 'iPadOS' : 'iOS', broadcast)} />;
  }
  return settingsFeature('callAudio', device) ? <DesktopCallAudioRow /> : null;
}

function DesktopCallAudioRow() {
  const [permission, setPermission] = useState<CallAudioPermission | null>(null);
  const [busy, setBusy] = useState(false);

  const read = useCallback(() => {
    permissionService
      .getCallAudio()
      .then(setPermission)
      .catch((error) => console.error('Failed to read the call audio permission:', error));
  }, []);

  useEffect(() => {
    read();
    window.addEventListener('focus', read);
    return () => window.removeEventListener('focus', read);
  }, [read]);

  const ask = async () => {
    setBusy(true);
    try {
      // About half a second: the system prompt is triggered by starting the same tap a recording uses.
      setPermission(await permissionService.requestCallAudio());
    } catch (error) {
      console.error('Failed to request the call audio permission:', error);
      toast.error('Could not ask for system audio access', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setBusy(false);
    }
  };

  switch (callAudioRowState(permission)) {
    case 'hidden':
      return null;
    case 'loading':
      return <ValueRow title="Call audio" description={OTHER_SIDE} />;
    case 'recorded':
      return <ValueRow title="Call audio" description={OTHER_SIDE} value="Recorded" />;
    case 'allow':
      return (
        <ButtonRow
          title="Call audio"
          description={`${OTHER_SIDE} Skjald needs permission to record system audio.`}
          actionLabel={busy ? 'Asking…' : 'Allow'}
          onAction={ask}
          disabled={busy}
        />
      );
    case 'open-settings':
      return (
        <ButtonRow
          title="Call audio"
          description="System audio recording is off for Skjald. Turn it on in System Settings, then come back."
          actionLabel={busy ? 'Opening…' : 'Open System Settings'}
          onAction={ask}
          disabled={busy}
        />
      );
  }
}
