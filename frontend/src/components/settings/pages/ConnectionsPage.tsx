'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { CalendarSettings } from '@/components/CalendarSettings';
import { localApiService } from '@/services/localApiService';
import { sessionService, type Destination } from '@/services/sessionService';
import { webhookService } from '@/services/webhookService';
import { ConfirmDialog } from '../ConfirmDialog';
import { developerSummary, maskinDescription, maskinDestination } from '../destinations';
import { NewWebhookDialog } from '../NewWebhookDialog';
import { ButtonRow, SettingsCard } from '../rows';
import { useSettingsNav } from '../nav';

/**
 * Settings > Connections. Opens the "Webhooks and local API" sub-page.
 *
 * Design rows (prototype `connections`):
 * - "Calendars" ("Titles and attendees inside a meeting's recorded window are read live to suggest
 *   speaker names. Nothing is stored unless you apply a suggestion."): ButtonRow "Google
 *   Calendar" ("Connected as <email>", Disconnect), ButtonRow "Microsoft Outlook Calendar"
 *   ("Not connected", Connect).
 * - "Apps" ("An app only receives what you send it."): ButtonRow "Maskin" (connected state, or
 *   "Connect with Maskin"). Maskin is a destination like any webhook: the row reads the
 *   destination named Maskin, and "Connect with Maskin" opens the new-webhook flow with the name
 *   filled in, since the endpoint is your workspace's own. There is no OAuth to Maskin, so the
 *   prototype's workspace name and "14 tasks sent" are not shown.
 * - "For developers": ButtonRow "Webhooks and local API" ("<n> webhooks · local API on", Manage)
 *   opens `webhooks`.
 */
export function ConnectionsPage() {
  const { open } = useSettingsNav();
  const [destinations, setDestinations] = useState<Destination[] | null>(null);
  const [apiOn, setApiOn] = useState<boolean | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const [working, setWorking] = useState(false);

  const load = useCallback(async () => {
    const [list, api] = await Promise.all([
      sessionService.listDestinations().catch(() => null),
      localApiService.getStatus().catch(() => null),
    ]);
    setDestinations(list);
    setApiOn(api ? api.enabled : null);
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const maskin = destinations ? maskinDestination(destinations) : null;

  const disconnectMaskin = async () => {
    if (!maskin) return;
    setWorking(true);
    try {
      await webhookService.deleteWebhook(maskin.id);
      toast.success('Maskin disconnected');
      await load();
    } catch (err) {
      console.error('Error disconnecting Maskin:', err);
      toast.error('Failed to disconnect Maskin');
    } finally {
      setWorking(false);
    }
  };

  return (
    <>
      <CalendarSettings />

      <SettingsCard title="Apps" description="An app only receives what you send it.">
        <ButtonRow
          title="Maskin"
          description={destinations ? maskinDescription(maskin) : undefined}
          actionLabel={maskin ? 'Disconnect' : 'Connect with Maskin'}
          disabled={!destinations || working}
          onAction={maskin ? () => setDisconnecting(true) : () => setConnecting(true)}
        />
      </SettingsCard>

      <SettingsCard title="For developers">
        <ButtonRow
          title="Webhooks and local API"
          description={
            destinations && apiOn !== null ? developerSummary(destinations.length, apiOn) : undefined
          }
          actionLabel="Manage"
          onAction={() => open('webhooks')}
        />
      </SettingsCard>

      <NewWebhookDialog open={connecting} onOpenChange={setConnecting} initialName="Maskin" onSaved={load} />
      <ConfirmDialog
        open={disconnecting}
        onOpenChange={setDisconnecting}
        title="Disconnect Maskin?"
        body="Skjald stops sending outcomes to Maskin, and any tag that sent there on its own asks each time again."
        confirmLabel="Disconnect"
        onConfirm={disconnectMaskin}
      />
    </>
  );
}
