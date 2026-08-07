'use client';

import { WebhookSettings } from '@/components/WebhookSettings';
import { LocalApiSettings } from '@/components/LocalApiSettings';

export default function IosDeveloperSettingsPage() {
  return (
    <div className="space-y-8 px-4 py-6">
      <div>
        <h3 className="mb-3 text-sm font-medium text-muted-foreground">Webhooks</h3>
        <WebhookSettings />
      </div>
      <div>
        <h3 className="mb-3 text-sm font-medium text-muted-foreground">Local API</h3>
        <LocalApiSettings />
      </div>
    </div>
  );
}
