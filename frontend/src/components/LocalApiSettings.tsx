import { useState, useEffect, useCallback, type ReactNode } from 'react';
import { toast } from 'sonner';
import { localApiService, LocalApiStatus } from '@/services/localApiService';
import { localApiAddress } from './settings/destinations';
import { ConfirmDialog } from './settings/ConfirmDialog';

import { ButtonRow, InputRow, PathRow, SettingsCard, SettingsRow, SwitchRow } from './settings/rows';
import { useSettingsDevice } from './settings/nav';
import { settingsDeviceName } from './settings/model';

/**
 * Settings > Connections > Webhooks and local API > "Local API" (prototype `advanced`): a REST
 * API on the loopback address for scripts and tools on the device. The key is stored hashed, so
 * it is shown once, when it is made; a lost one is regenerated, not read back.
 *
 * v5.1: the switch is one row of a top card ("Serves meetings on this Mac."), with `lead` (the
 * Models row) under it; the address, port and token sit in their own card below while it is on.
 */
export function LocalApiSettings({ lead }: { lead?: ReactNode }) {
  const device = useSettingsDevice();
  const [status, setStatus] = useState<LocalApiStatus | null>(null);
  const [portDraft, setPortDraft] = useState('');
  const [savingPort, setSavingPort] = useState(false);
  const [toggling, setToggling] = useState(false);
  const [regenerating, setRegenerating] = useState(false);
  const [confirmingKey, setConfirmingKey] = useState(false);
  // The key just made, kept on screen until the page is left.
  const [newKey, setNewKey] = useState<string | null>(null);

  const loadStatus = useCallback(async () => {
    try {
      const data = await localApiService.getStatus();
      setStatus(data);
      setPortDraft(String(data.port));
    } catch (err) {
      console.error('Error loading local API status:', err);
      toast.error('Failed to load local API status');
    }
  }, []);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const showNewKey = (key: string) => {
    setNewKey(key);
    navigator.clipboard.writeText(key).catch(() => {});
  };

  const handleToggle = async (enabled: boolean) => {
    setToggling(true);
    try {
      if (enabled) {
        const key = await localApiService.enable();
        if (key) showNewKey(key);
      } else {
        await localApiService.disable();
        setNewKey(null);
      }
      await loadStatus();
    } catch (err) {
      console.error('Error toggling local API:', err);
      toast.error(`Failed to ${enabled ? 'enable' : 'disable'} local API`);
    } finally {
      setToggling(false);
    }
  };

  const handleSavePort = async () => {
    const port = Number(portDraft);
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      toast.error('Port must be a number between 1024 and 65535');
      return;
    }

    setSavingPort(true);
    try {
      await localApiService.setPort(port);
      toast.success('Port updated');
      await loadStatus();
    } catch (err) {
      console.error('Error setting local API port:', err);
      toast.error(`Failed to update port: ${err}`);
    } finally {
      setSavingPort(false);
    }
  };

  const handleRegenerateKey = async () => {
    setRegenerating(true);
    try {
      showNewKey(await localApiService.regenerateKey());
      await loadStatus();
    } catch (err) {
      console.error('Error regenerating local API key:', err);
      toast.error('Failed to regenerate API key');
    } finally {
      setRegenerating(false);
    }
  };

  const copy = async (text: string, done: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(done);
    } catch {
      toast.error('Failed to copy');
    }
  };

  const baseUrl = status ? `${localApiAddress(status.port)}/api/v1` : '';
  const keySince = status?.key_created_at
    ? new Date(status.key_created_at).toLocaleString(undefined, { hour12: false })
    : null;

  return (
    <>
      <SettingsCard>
        <SwitchRow
          title="Local API"
          description={
            status?.enabled && !status.running
              ? 'On, but not listening. Check that the port is free.'
              : `Serves meetings on this ${settingsDeviceName(device)}.`
          }
          checked={!!status?.enabled}
          disabled={!status || toggling}
          onCheckedChange={handleToggle}
        />
        {lead}
      </SettingsCard>
      {status?.enabled && (
        <SettingsCard title="Local API" description="Bound to 127.0.0.1, never exposed to the network.">
          <>
            <PathRow
              title="Address"
              path={baseUrl}
              actions={[{ label: 'Copy', onClick: () => copy(baseUrl, 'Base URL copied to clipboard') }]}
            />
            <InputRow
              title="Port"
              description="1024 to 65535. The API restarts on the new port."
              mono
              value={portDraft}
              onChange={setPortDraft}
              onEnter={handleSavePort}
              action={{
                label: savingPort ? 'Saving…' : 'Save',
                onClick: handleSavePort,
                disabled: savingPort || portDraft === String(status.port),
              }}
            />
            <ButtonRow
              title="Token"
              description={
                status.has_api_key
                  ? `Active${keySince ? ` since ${keySince}` : ''}. Send it as "Authorization: Bearer <token>". It is shown once, so a lost one is replaced, not read back.`
                  : 'No token yet.'
              }
              actionLabel={regenerating ? 'Regenerating…' : 'Regenerate'}
              disabled={regenerating}
              onAction={() => setConfirmingKey(true)}
            />
            {newKey && (
              <PathRow
                title="New token · shown once"
                description="Copied to your clipboard. Keep it somewhere safe."
                path={newKey}
                actions={[{ label: 'Copy', onClick: () => copy(newKey, 'Token copied to clipboard') }]}
              />
            )}
            <SettingsRow description="See docs/local-api.md in the Skjald repository for the full endpoint reference." />
          </>
        </SettingsCard>
      )}

      <ConfirmDialog
        open={confirmingKey}
        onOpenChange={setConfirmingKey}
        title="Regenerate the token?"
        body="Any script or tool using the current token will need to be updated."
        confirmLabel="Regenerate"
        onConfirm={handleRegenerateKey}
      />
    </>
  );
}
