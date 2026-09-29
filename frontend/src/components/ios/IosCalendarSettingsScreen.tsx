'use client';

import { useCallback, useEffect, useState } from 'react';
import { IosDeleteDialog } from './home/IosDeleteDialog';
import { Calendar } from 'lucide-react';
import { toast } from 'sonner';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';

export type ProviderKey = 'google' | 'microsoft';

export const PROVIDERS: Record<ProviderKey, { label: string; service: typeof calendarService }> = {
  google: { label: 'Google Calendar', service: calendarService },
  microsoft: { label: 'Outlook Calendar', service: microsoftCalendarService },
};

interface ProviderRowProps {
  providerKey: ProviderKey;
  onStatusChange: (key: ProviderKey, status: CalendarConnectionStatus | null) => void;
}

function ProviderRow({ providerKey, onStatusChange }: ProviderRowProps) {
  const { label, service } = PROVIDERS[providerKey];
  const [status, setStatus] = useState<CalendarConnectionStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [working, setWorking] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      const data = await service.getStatus();
      setStatus(data);
      onStatusChange(providerKey, data);
    } catch (err) {
      console.error(`Error loading ${label} status:`, err);
    } finally {
      setLoading(false);
    }
    // service/label/providerKey/onStatusChange are all stable for a given row.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const handleConnect = async () => {
    setWorking(true);
    try {
      const email = await service.connect();
      toast.success(`Connected as ${email}`);
      await loadStatus();
    } catch (err) {
      console.error(`Error connecting ${label}:`, err);
      // Deliberately surfaces the raw Rust-side error string rather than a generic message -
      // this is the only practical way to see it on-device right now (Rust logs on iOS don't
      // reach `devicectl device process launch --console`, unlike stdout on desktop).
      toast.error(`Failed to connect ${label}`, { description: String(err), duration: 30000 });
    } finally {
      setWorking(false);
    }
  };

  // In-app confirmation: WKWebView (wry) implements no JavaScript confirm panel,
  // so window.confirm() returns false at once and Disconnect never ran.
  const [confirming, setConfirming] = useState(false);
  const handleDisconnect = async () => {
    setConfirming(false);
    setWorking(true);
    try {
      await service.disconnect();
      toast.success(`${label} disconnected`);
      await loadStatus();
    } catch (err) {
      console.error(`Error disconnecting ${label}:`, err);
      toast.error(`Failed to disconnect ${label}`);
    } finally {
      setWorking(false);
    }
  };

  return (
    <div className="flex items-center gap-3 border-t border-border px-5 py-[17px]">
      <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-blue-50">
        <Calendar className="h-[18px] w-[18px] text-blue-500" strokeWidth={1.8} />
      </div>
      <div className="min-w-0 flex-1">
        <div className="truncate text-[16.5px] font-semibold tracking-[-0.01em] text-foreground">{label}</div>
        <div className="mono-label mt-[3px] text-muted-foreground">
          {loading ? 'Loading…' : status ? `Connected as ${status.email}` : 'Not connected'}
        </div>
      </div>
      <button
        type="button"
        disabled={loading || working}
        onClick={status ? () => setConfirming(true) : handleConnect}
        className="mono-label shrink-0 rounded-full px-3 py-[7px] text-accent active:bg-muted disabled:opacity-60"
      >
        {working ? 'Working…' : status ? 'Disconnect' : 'Connect'}
      </button>
      <IosDeleteDialog
        title={confirming ? label : null}
        heading={`Disconnect ${label}?`}
        body="This removes the stored connection. Upcoming meetings from it stop appearing on Home."
        confirmLabel="Disconnect"
        onKeep={() => setConfirming(false)}
        onDelete={handleDisconnect}
      />
    </div>
  );
}

/**
 * Settings > Integrations > Calendar: connect/disconnect Google and Outlook calendars.
 * The calendar has no screen of its own on iPhone any more; it only feeds the upcoming
 * rows on the Home timeline. Renders no header of its own - IosTopNav supplies the back
 * button + "Calendar" title.
 */
export function IosCalendarSettingsScreen() {
  return (
    <div className="flex-1 pb-6">
      <div className="mono-label px-5 pb-2 pt-5 text-muted-foreground">Calendars</div>
      <ProviderRow providerKey="google" onStatusChange={() => {}} />
      <ProviderRow providerKey="microsoft" onStatusChange={() => {}} />
      <p className="border-t border-border px-5 py-4 text-[13px] leading-snug text-muted-foreground">
        When connected, event titles and attendee names within a meeting&apos;s recorded time window are fetched live to
        suggest speaker names - never stored unless you apply a suggestion.
      </p>
    </div>
  );
}
