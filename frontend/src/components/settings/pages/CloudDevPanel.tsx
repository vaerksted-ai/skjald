'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { cloudDevLine } from '@/lib/cloudState';
import { cloudDevEnabled, cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import { ENABLE_OWN_SERVER } from '../model';
import { ButtonRow, InputRow, SettingsCard, SettingsEyebrow, SettingsNote, ValueRow } from '../rows';

/**
 * Internal testing only: point this app at a test service, with or without a beta key.
 *
 * - **No key**: save the address, then "Dev sign in (email)" signs in without a code (the service
 *   must run with `DEV_LOGIN=1`), or sign in the normal way above. A new account gets the trial.
 * - **A beta key** (one of the service's `API_KEYS`): no account, no plan, no quota.
 *
 * Shown in developer mode (`cloudDevEnabled`), with every row. With `ENABLE_OWN_SERVER` on it is also shown to
 * everyone as "Your own server": the address, the key and Forget, without the developer sign-in. Changing the
 * address forgets the previous token, because a token belongs to the service that issued it.
 */
export function CloudDevPanel({ cloud }: { cloud: CloudStatusController }) {
  const { status } = cloud;
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [devEmail, setDevEmail] = useState('');
  const [busy, setBusy] = useState(false);

  // Start from what the core already uses, once it has told us.
  useEffect(() => {
    if (status?.serviceUrl) setUrl((current) => current || status.serviceUrl || '');
  }, [status?.serviceUrl]);

  const dev = cloudDevEnabled();
  if (!dev && !ENABLE_OWN_SERVER) return null;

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
    run('Could not save the address', async () => {
      if (key.trim()) {
        await cloudService.setConnection(url.trim(), key.trim());
        return 'Using the beta key.';
      }
      await cloudService.setServiceUrl(url.trim());
      return 'Address saved. Sign in to use it.';
    });

  const devSignIn = () =>
    run('Dev sign in failed', async () => {
      if (url.trim()) await cloudService.setServiceUrl(url.trim());
      const next = await cloudService.devSignIn(devEmail.trim());
      return `Signed in as ${next.account?.email ?? devEmail.trim()}.`;
    });

  const forget = () =>
    run('Could not forget the connection', async () => {
      await cloudService.clearConnection();
      setUrl('');
      return 'Forgotten on this device.';
    });

  return (
    <div className="mb-6">
      <SettingsEyebrow className="mb-2">{dev ? 'Developer: test service' : 'Your own server'}</SettingsEyebrow>
      <SettingsCard>
        <ValueRow title={dev ? 'Signed in as' : 'Connected to'} value={cloudDevLine(status)} />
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
          title={dev ? 'Beta key' : 'App key'}
          description={
            dev ? 'Optional. Leave empty to sign in with an account.' : "The key your IT department set in the server's API_KEYS."
          }
          value={key}
          onChange={setKey}
          type="password"
          mono
          disabled={busy}
          onEnter={() => void connect()}
        />
        {dev && (
          <InputRow
            title="Dev sign in (email)"
            description="No code: needs a service started with DEV_LOGIN=1. Uses the address above."
            value={devEmail}
            onChange={setDevEmail}
            placeholder="tester@example.com"
            type="email"
            disabled={busy}
            onEnter={() => void devSignIn()}
            action={{ label: 'Sign in', onClick: () => void devSignIn(), disabled: busy || !devEmail.trim() }}
          />
        )}
        <ButtonRow
          title="Save address"
          description={`Saves the address (or the ${dev ? 'beta' : 'app'} key). A different address forgets the previous token.`}
          actionLabel={busy ? 'Working…' : 'Save'}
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
      <SettingsNote className="mt-2">
        {dev
          ? 'Only visible in developer mode. See docs/CLOUD_INTERNAL_TESTING.md.'
          : 'Recordings you send to Cloud go to this server, not to Værksted Cloud. The privacy text elsewhere in the app describes Værksted Cloud and does not apply. Press Forget to go back.'}
      </SettingsNote>
    </div>
  );
}
