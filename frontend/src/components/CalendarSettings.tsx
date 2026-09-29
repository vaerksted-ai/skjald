import { useState, useEffect, useCallback } from 'react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import { SettingsRow } from './settings/SettingsGroup';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { confirmAction } from '@/lib/confirmAction';

type CalendarProvider = 'google' | 'microsoft';

const PROVIDERS: Record<
  CalendarProvider,
  { label: string; service: { getStatus: () => Promise<CalendarConnectionStatus | null>; connect: () => Promise<string>; disconnect: () => Promise<void> } }
> = {
  google: { label: 'Google Calendar', service: calendarService },
  microsoft: { label: 'Microsoft Outlook Calendar', service: microsoftCalendarService },
};

interface CalendarSettingsProps {
  provider: CalendarProvider;
}

export function CalendarSettings({ provider }: CalendarSettingsProps) {
  const { label, service } = PROVIDERS[provider];
  const [status, setStatus] = useState<CalendarConnectionStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [toggling, setToggling] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      const data = await service.getStatus();
      setStatus(data);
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

  const handleConnect = async () => {
    setToggling(true);
    try {
      const email = await service.connect();
      toast.success(`Connected as ${email}`);
      await loadStatus();
    } catch (err) {
      console.error(`Error connecting ${label}:`, err);
      toast.error(`Failed to connect ${label}: ${err}`);
    } finally {
      setToggling(false);
    }
  };

  const handleDisconnect = async () => {
    if (!(await confirmAction(`Disconnect ${label}? This removes the stored connection.`, { okLabel: 'Disconnect' }))) return;

    setToggling(true);
    try {
      await service.disconnect();
      toast.success(`${label} disconnected`);
      await loadStatus();
    } catch (err) {
      console.error(`Error disconnecting ${label}:`, err);
      toast.error(`Failed to disconnect ${label}`);
    } finally {
      setToggling(false);
    }
  };

  if (loading) {
    return <p className="text-sm text-muted-foreground">Loading calendar settings...</p>;
  }

  return (
    <SettingsRow
      title={label}
      description={
        status
          ? `Connected as ${status.email}. Event titles and attendee names/emails within a meeting's recorded time window are fetched live to suggest speaker names — never stored unless you apply a suggestion.`
          : `Not connected. When connected, event titles and attendee names/emails within a meeting's recorded time window are fetched live to suggest speaker names — never stored unless you apply a suggestion.`
      }
      control={
        <Button
          type="button"
          size="sm"
          variant={status ? 'outline' : 'default'}
          disabled={toggling}
          onClick={status ? handleDisconnect : handleConnect}
        >
          {toggling ? 'Working...' : status ? 'Disconnect' : 'Connect'}
        </Button>
      }
    />
  );
}
