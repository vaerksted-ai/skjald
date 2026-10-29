'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { permissionService, type MicrophoneStatus } from '@/services/permissionService';
import { ButtonRow, SettingsCard, SettingsNote, ValueRow } from '../rows';
import { CallAudioRow } from '../rows/CallAudioRow';
import { useSettingsNav } from '../nav';

/**
 * Settings > Permissions: what Skjald may hear, in the words of the first-run checklist.
 * "Transcribe my voice" is the microphone; "Transcribe other people's voices" is the Mac's
 * System Audio Recording (CallAudioRow, which owns that row's states). Both answers are given in
 * the system's own windows, so they are read again whenever this window regains focus.
 */
export function PermissionsPage() {
  const { device } = useSettingsNav();
  const [microphone, setMicrophone] = useState<MicrophoneStatus | null>(null);
  const [busy, setBusy] = useState(false);

  const read = useCallback(() => {
    permissionService
      .getMicrophone()
      .then(setMicrophone)
      .catch((error) => console.error('Failed to read the microphone permission:', error));
  }, []);

  useEffect(() => {
    read();
    window.addEventListener('focus', read);
    return () => window.removeEventListener('focus', read);
  }, [read]);

  const allow = async () => {
    setBusy(true);
    try {
      await permissionService.requestMicrophone();
      read();
    } catch (error) {
      toast.error('Could not ask for the microphone', { description: error instanceof Error ? error.message : String(error) });
    } finally {
      setBusy(false);
    }
  };

  const openSystemSettings = () =>
    invoke('open_system_settings', { preferencePane: 'Privacy_Microphone' }).catch((error) =>
      console.error('Could not open System Settings:', error),
    );

  const voice = 'Transcribe my voice';
  return (
    <>
      <SettingsCard>
        {microphone === null && <ValueRow title={voice} />}
        {microphone === 'authorized' && <ValueRow title={voice} value="Enabled" />}
        {microphone === 'not_determined' && (
          <ButtonRow
            title={voice}
            description="Skjald needs the microphone to record."
            actionLabel={busy ? 'Asking…' : 'Allow'}
            onAction={allow}
            disabled={busy}
          />
        )}
        {microphone === 'denied' &&
          (device === 'mac' ? (
            <ButtonRow
              title={voice}
              description="Microphone access is off for Skjald. Turn it on in System Settings, then come back."
              actionLabel="Open System Settings"
              onAction={() => void openSystemSettings()}
            />
          ) : (
            <ValueRow
              title={voice}
              description="Microphone access is off. Turn it on in Settings → Skjald → Microphone, then come back."
              value="Off"
            />
          ))}
        <CallAudioRow />
      </SettingsCard>
      <SettingsNote>Skjald listens only while you record. Audio stays on this {device === 'mac' ? 'Mac' : 'device'} unless you turn on Skjald Cloud.</SettingsNote>
    </>
  );
}
