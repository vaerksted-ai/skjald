'use client';

import { LocalApiSettings } from '@/components/LocalApiSettings';
import { DestinationsCard } from '../DestinationsCard';
import { SettingsCard, ValueRow } from '../rows';
import { useSettingsNav } from '../nav';

/**
 * Settings > Connections > Webhooks and local API (sub-page `webhooks`).
 *
 * Design rows (prototype `advanced`):
 * - "Webhooks" ("Where an outcome can go when you send it. A tag can send on its own; everything
 *   else waits for a click. Audio never travels."): one row per webhook (URL · what it sends,
 *   the tag rule as "Automatic for <tag>" or "Ask each time"), then "New webhook" ("Name, URL,
 *   signing secret, a test payload before it can be saved.", Add). See DestinationsCard.
 * - "Local API" ("A localhost API for scripts on this machine."): SwitchRow "Enable local API",
 *   the address, the port and the token. See LocalApiSettings.
 *
 * The row at the foot is the only way to the raw pre-v4 developer page (`developer`): Developer
 * settings never sit at the top level.
 */
export function WebhooksPage() {
  const { open } = useSettingsNav();
  return (
    <>
      <DestinationsCard />
      <LocalApiSettings />
      <SettingsCard>
        <ValueRow
          title="Developer"
          description="The raw webhooks, with event types, test pings and delivery history."
          onPress={() => open('developer')}
        />
      </SettingsCard>
    </>
  );
}
