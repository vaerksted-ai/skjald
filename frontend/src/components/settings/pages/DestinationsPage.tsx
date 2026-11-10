'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { sessionService, type Destination } from '@/services/sessionService';
import { webhookService } from '@/services/webhookService';
import {
  NO_DESTINATIONS,
  SEND_TO_INTRO,
  destinationDetail,
  destinationKindLine,
  maskinDescription,
  maskinDestination,
} from '../destinations';
import { NewWebhookDialog } from '../NewWebhookDialog';
import { ButtonRow, SettingsCard, SettingsIntro, SettingsNote, SwitchRow } from '../rows';

/**
 * Settings > Where outcomes go (prototype `dest`): one switch per destination, and "Add a
 * webhook". A destination is a webhook, so a switch is the webhook's own `enabled`; the tag
 * rule that sends for it on its own, the local API and the raw event list live under Developer
 * (desktop). Audio never travels: a destination gets the outcome and, only if it was set up
 * that way, the transcript.
 */
export function DestinationsPage() {
  const [destinations, setDestinations] = useState<Destination[] | null>(null);
  const [adding, setAdding] = useState<string | null>(null);

  const load = useCallback(async () => {
    setDestinations(await sessionService.listDestinations().catch(() => null));
  }, []);
  useEffect(() => {
    void load();
  }, [load]);

  const toggle = async (destination: Destination, enabled: boolean) => {
    // The switch moves at once and goes back if the core refuses.
    setDestinations((list) => list?.map((d) => (d.id === destination.id ? { ...d, enabled } : d)) ?? null);
    try {
      await webhookService.toggleWebhook(destination.id, enabled);
    } catch (error) {
      console.error('Failed to switch a destination:', error);
      toast.error(`Could not switch ${destination.name}`);
      await load();
    }
  };

  const maskin = destinations ? maskinDestination(destinations) : null;

  return (
    <>
      <SettingsIntro>{SEND_TO_INTRO}</SettingsIntro>

      {destinations && destinations.length > 0 && (
        <SettingsCard>
          {destinations.map((d) => {
            const detail = destinationDetail(d);
            const kind = destinationKindLine(d);
            const { failed } = detail;
            const text = kind ? `${kind} · ${detail.text}` : detail.text;
            return (
              <SwitchRow
                key={d.id}
                title={d.name}
                description={<span className={failed ? 'text-pink' : undefined}>{text}</span>}
                checked={d.enabled}
                onCheckedChange={(enabled) => void toggle(d, enabled)}
              />
            );
          })}
        </SettingsCard>
      )}
      {destinations && destinations.length === 0 && (
        <div className="mb-6">
          <div className="text-[1.0625rem] font-bold tracking-[-0.01em] text-fg">{NO_DESTINATIONS.title}</div>
          <SettingsNote className="mt-1.5">{NO_DESTINATIONS.body}</SettingsNote>
        </div>
      )}

      {destinations && !maskin && (
        <SettingsCard title="Apps" description="An app only receives what you send it.">
          <ButtonRow
            title="Maskin"
            description={maskinDescription(null)}
            actionLabel="Connect with Maskin"
            onAction={() => setAdding('Maskin')}
          />
        </SettingsCard>
      )}

      <button
        type="button"
        onClick={() => setAdding('')}
        className="glass press min-h-[50px] py-2 w-full text-[0.9375rem] font-semibold text-cyan hover:border-cyan/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        Add a webhook
      </button>
      <SettingsNote className="mt-3.5">
        Webhooks carry the outcome and, if you allow it, the transcript. Signed with a secret shown once.
      </SettingsNote>

      <NewWebhookDialog
        open={adding !== null}
        onOpenChange={(open) => !open && setAdding(null)}
        initialName={adding ?? ''}
        onSaved={load}
      />
    </>
  );
}
