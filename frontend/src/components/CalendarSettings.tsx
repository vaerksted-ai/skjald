import { useState, useEffect, useCallback } from 'react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';

export function CalendarSettings() {
  const [status, setStatus] = useState<CalendarConnectionStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [toggling, setToggling] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      const data = await calendarService.getStatus();
      setStatus(data);
    } catch (err) {
      console.error('Error loading calendar connection status:', err);
      toast.error('Failed to load calendar connection status');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const handleConnect = async () => {
    setToggling(true);
    try {
      const email = await calendarService.connect();
      toast.success(`Connected as ${email}`);
      await loadStatus();
    } catch (err) {
      console.error('Error connecting Google Calendar:', err);
      toast.error(`Failed to connect Google Calendar: ${err}`);
    } finally {
      setToggling(false);
    }
  };

  const handleDisconnect = async () => {
    if (!confirm('Disconnect Google Calendar? This removes the stored connection.')) return;

    setToggling(true);
    try {
      await calendarService.disconnect();
      toast.success('Google Calendar disconnected');
      await loadStatus();
    } catch (err) {
      console.error('Error disconnecting Google Calendar:', err);
      toast.error('Failed to disconnect Google Calendar');
    } finally {
      setToggling(false);
    }
  };

  if (loading) {
    return <p className="text-sm text-gray-500">Loading calendar settings...</p>;
  }

  return (
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between">
        <div>
          <p className="text-sm font-medium text-gray-900">
            Google Calendar{' '}
            <span
              className={`ml-1 inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium ${
                status ? 'bg-green-50 text-green-700' : 'bg-gray-100 text-gray-700'
              }`}
            >
              {status ? `Connected as ${status.email}` : 'Not connected'}
            </span>
          </p>
          <p className="text-xs text-gray-500 mt-0.5">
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
