'use client';

import { ProviderRow } from './IosCalendarScreen';

/**
 * Settings > Integrations > Calendar: connect/disconnect Google and Outlook calendars.
 * Unlike IosCalendarScreen (the top-nav Calendar tab, which hides these rows once a
 * calendar is connected and shows upcoming meetings instead), this screen always shows
 * the connect/disconnect controls - managing the connection is the whole point here.
 * Renders no header of its own - IosTopNav supplies the back button + "Calendar" title.
 */
export function IosCalendarSettingsScreen() {
  return (
    <div className="flex-1 pb-6">
      <div className="mono-label px-5 pb-2 pt-5 text-muted-foreground">Calendars</div>
      <ProviderRow providerKey="google" onStatusChange={() => {}} />
      <ProviderRow providerKey="microsoft" onStatusChange={() => {}} />
      <p className="border-t border-border px-5 py-4 text-[13px] leading-snug text-muted-foreground">
        When connected, event titles and attendee names within a meeting&apos;s recorded time
        window are fetched live to suggest speaker names - never stored unless you apply a
        suggestion.
      </p>
    </div>
  );
}
