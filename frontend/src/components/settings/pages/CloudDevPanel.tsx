'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { cloudDevLine } from '@/lib/cloudState';
import { cloudDevEnabled, cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import { ButtonRow, InputRow, SettingsCard, SettingsEyebrow, SettingsNote, ValueRow } from '../rows';

/**
 * Internal testing only: point this app at a test service, with or without a beta key.
 *
 * - **No key**: the app registers this install with the service and uses its free trial, which
 *   is what a real person gets. Start the service with a long `TRIAL_SECONDS` to test more.
 * - **A beta key** (one of the service's `API_KEYS`): no install, no plan, no quota.
 *
 * Shown only in developer mode (`cloudDevEnabled`). Changing the address forgets the previous
 * token, because a token belongs to the service that issued it.
 */
export function CloudDevPanel({ cloud }: { cloud: CloudStatusController }) {
  const { status } = cloud;
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState(false);

  // Start from what the core already uses, once it has told us.
  useEffect(() => {
    if (status?.serviceUrl) setUrl((current) => current || status.serviceUrl || '');
  }, [status?.serviceUrl]);

  if (!cloudDevEnabled()) return null;

  const run = async (failure: string, work: () => Promise<string>) => {
    setBusy(true);
    try {
      toast.success(await work());
      setKey('');
    } catch (e) {
      toast.error(failure, { description: errorMessage(e) });
    } finally {
      setBusy(false);
      await cloud.refresh();
    }
  };

  const connect = () =>
    run('Could not connect', async () => {
      if (key.trim()) {
        await cloudService.setConnection(url.trim(), key.trim());
        return 'Using the beta key.';
      }
      await cloudService.setServiceUrl(url.trim());
      const next = await cloudService.connect();
      return next.plan === 'cloud' ? 'Connected, on the cloud plan.' : 'Connected, on the free trial.';
    });

  const forget = () =>
    run('Could not forget the connection', async () => {
      await cloudService.clearConnection();
      setUrl('');
      return 'Forgotten on this device.';
    });

  return (
    <div className="mb-6">
      <SettingsEyebrow className="mb-2">Developer: test service</SettingsEyebrow>
      <SettingsCard>
        <ValueRow title="Connected as" value={cloudDevLine(status)} />
        <InputRow
          title="Service address"
          description="https://, or http://localhost:8787 for a service on this Mac."
          value={url}
          onChange={setUrl}
          placeholder="https://cloud.example.com"
          type="url"
          mono
          disabled={busy}
          onEnter={() => void connect()}
        />
        <InputRow
          title="Beta key"
          description="Optional. Leave empty to register this install and use the free trial."
          value={key}
          onChange={setKey}
          type="password"
          mono
          disabled={busy}
          onEnter={() => void connect()}
        />
        <ButtonRow
          title="Connect"
          description="Saves the address and connects. A different address forgets the previous token."
          actionLabel={busy ? 'Working…' : 'Connect'}
          disabled={busy || !url.trim()}
          onAction={() => void connect()}
        />
        <ButtonRow
          title="Forget this connection"
          description="Clears the address and token on this device. Nothing is deleted on the service."
          actionLabel="Forget"
          variant="destructive"
          disabled={busy}
          onAction={() => void forget()}
        />
      </SettingsCard>
      <SettingsNote className="mt-2">Only visible in developer mode. See docs/CLOUD_INTERNAL_TESTING.md.</SettingsNote>
    </div>
  );
}
