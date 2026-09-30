'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { ConfirmDialog } from './settings/ConfirmDialog';
import { ButtonRow, SettingsCard } from './settings/rows';

type CalendarProvider = 'google' | 'microsoft';

interface CalendarService {
  getStatus: () => Promise<CalendarConnectionStatus | null>;
  connect: () => Promise<string>;
  disconnect: () => Promise<void>;
}

const PROVIDERS: Record<CalendarProvider, { label: string; service: CalendarService }> = {
  google: { label: 'Google Calendar', service: calendarService },
  microsoft: { label: 'Microsoft Outlook Calendar', service: microsoftCalendarService },
};

function CalendarRow({ provider }: { provider: CalendarProvider }) {
  const { label, service } = PROVIDERS[provider];
  const [status, setStatus] = useState<CalendarConnectionStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [working, setWorking] = useState(false);
  const [confirming, setConfirming] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      setStatus(await service.getStatus());
    } catch (err) {
      console.error(`Error loading ${label} connection status:`, err);
      toast.error(`Failed to load ${label} connection status`);
    } finally {
      setLoading(false);
    }
  }, [service, label]);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const connect = async () => {
    setWorking(true);
    try {
      const email = await service.connect();
      toast.success(`Connected as ${email}`);
      await loadStatus();
    } catch (err) {
      console.error(`Error connecting ${label}:`, err);
      // The raw core error is shown on purpose: on a device it is the only place to see it
      // (Rust logs on iOS do not reach the console).
      toast.error(`Failed to connect ${label}`, { description: String(err), duration: 30000 });
    } finally {
      setWorking(false);
    }
  };

  const disconnect = async () => {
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
    <>
      <ButtonRow
        title={label}
        description={loading ? 'Loading…' : status ? `Connected as ${status.email}` : 'Not connected'}
        actionLabel={working ? 'Working…' : status ? 'Disconnect' : 'Connect'}
        disabled={loading || working}
        onAction={status ? () => setConfirming(true) : connect}
      />
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={`Disconnect ${label}?`}
        body="This removes the stored connection. Upcoming meetings from it stop appearing on Home."
        confirmLabel="Disconnect"
        onConfirm={disconnect}
      />
    </>
  );
}

/** Settings > Connections > "Calendars" (prototype `connections`): Google and Outlook, connect or disconnect. */
export function CalendarSettings() {
  return (
    <SettingsCard
      title="Calendars"
      description="Titles and attendees inside a meeting's recorded window are read live to suggest speaker names. Nothing is stored unless you apply a suggestion."
    >
      <CalendarRow provider="google" />
      <CalendarRow provider="microsoft" />
    </SettingsCard>
  );
}
