'use client';

import { WebhookSettings } from '@/components/WebhookSettings';
import { LocalApiSettings } from '@/components/LocalApiSettings';

export default function IosDeveloperSettingsPage() {
  return (
    <div className="space-y-8 px-5 py-6">
      <div>
        <h3 className="mono-label mb-2 text-muted-foreground">Webhooks</h3>
        <WebhookSettings />
      </div>
      <div>
        <h3 className="mono-label mb-2 text-muted-foreground">Local API</h3>
        <LocalApiSettings />
      </div>
    </div>
  );
}
