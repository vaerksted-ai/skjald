'use client';

import { WebhookSettings } from '@/components/WebhookSettings';

/**
 * Settings > Connections > Webhooks and local API > Developer (sub-page `developer`), the
 * pre-v4 raw webhooks (event types, payload mode, test ping, delivery history, signing secret),
 * reached only from the foot of WebhooksPage. Not in the design. The local API, which used to
 * sit here too, is now a card on the Webhooks page, as in the prototype.
 */
export function DeveloperPage() {
  return <WebhookSettings />;
}
