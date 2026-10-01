'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { sessionService, type Destination } from '@/services/sessionService';
import {
  destinationDetail,
  ruleChoices,
  ruleLabel,
  ruleSelection,
  webhooksDescription,
} from './destinations';
import { NewWebhookDialog } from './NewWebhookDialog';
import { OptionDialog } from './OptionDialog';
import { ButtonRow, RowButton, SettingsCard, SettingsRow } from './rows';
import { useSettingsDevice } from './nav';

/**
 * Settings > Connections > Webhooks and local API > "Webhooks" (prototype `advanced`): the
 * destinations an outcome can be sent to, each with its tag rule, and "New webhook".
 *
 * A destination sends for at most one tag and a tag belongs to at most one destination (the core
 * enforces it, `api_set_destination_rule`). So the rule button opens a list of the tags that
 * exist instead of the prototype's blind cycle, and a tag that another destination holds says
 * whose rule it would move.
 */
export function DestinationsCard() {
  const device = useSettingsDevice();
  const touch = device === 'iphone' || device === 'ipad';
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tags, setTags] = useState<string[]>([]);
  const [ruleFor, setRuleFor] = useState<Destination | null>(null);
  const [adding, setAdding] = useState(false);

  const load = useCallback(async () => {
    const [list, tagList] = await Promise.all([
      sessionService.listDestinations().catch(() => []),
      sessionService.listTags().catch(() => []),
    ]);
    setDestinations(list);
    setTags(tagList.map((t) => t.name));
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const setRule = async (destination: Destination, tag: string) => {
    try {
      await invoke('api_set_destination_rule', { id: destination.id, tag: tag || null });
      await load();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  // The dialog shows the destination as it is now, not as it was when it opened.
  const current = ruleFor && (destinations.find((d) => d.id === ruleFor.id) ?? ruleFor);

  return (
    <>
      <SettingsCard title="Webhooks" description={webhooksDescription(touch)}>
        {destinations.map((d) => {
          const { text, failed } = destinationDetail(d);
          return (
            <SettingsRow
              key={d.id}
              title={d.name}
              description={<span className={failed ? 'text-signal' : undefined}>{text}</span>}
              control={<RowButton onClick={() => setRuleFor(d)}>{ruleLabel(d.auto_tag)}</RowButton>}
            />
          );
        })}
        <ButtonRow
          title="New webhook"
          description="Name, URL, signing secret, a test payload before it can be saved."
          actionLabel="Add"
          onAction={() => setAdding(true)}
        />
      </SettingsCard>

      {current && (
        <OptionDialog
          open
          onOpenChange={(open) => !open && setRuleFor(null)}
          title={`Send for ${current.name}`}
          description={
            tags.length === 0
              ? 'There are no tags yet. Tag a session and it will be offered here.'
              : 'A tag sends its outcome here on its own. Everything else waits until you share it.'
          }
          options={ruleChoices(current, destinations, tags)}
          selected={[ruleSelection(current, tags)]}
          onChange={(value) => setRule(current, value)}
        />
      )}

      <NewWebhookDialog open={adding} onOpenChange={setAdding} onSaved={load} />
    </>
  );
}
