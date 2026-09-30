'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Connections › Webhooks and local API (Destinations before v4). */
export default function Page() {
  return <SettingsRouter initial="webhooks" />;
}
