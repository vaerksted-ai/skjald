import { useState, useEffect, useCallback } from 'react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';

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
    if (!confirm(`Disconnect ${label}? This removes the stored connection.`)) return;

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
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between">
        <div>
          <p className="text-sm font-medium text-foreground">
            {label}{' '}
            <span
              className={`ml-1 inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${
                status ? 'bg-green-50 text-green-700' : 'bg-muted text-muted-foreground'
              }`}
            >
              {status ? `Connected as ${status.email}` : 'Not connected'}
            </span>
          </p>
          <p className="text-xs text-muted-foreground mt-0.5">
            When connected, event titles and attendee names/emails within a meeting&apos;s
            recorded time window are fetched live to suggest speaker names — never stored unless
            you apply a suggestion.
          </p>
        </div>
        <Button
          type="button"
          size="sm"
          variant={status ? 'outline' : 'default'}
          disabled={toggling}
          onClick={status ? handleDisconnect : handleConnect}
        >
          {toggling ? 'Working...' : status ? 'Disconnect' : 'Connect'}
        </Button>
      </div>
    </div>
  );
}
