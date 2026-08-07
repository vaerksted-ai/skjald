'use client';

import { useCallback, useEffect, useState } from 'react';
import { format, isToday, isTomorrow } from 'date-fns';
import { Calendar, ExternalLink, Video } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import {
  calendarService,
  CalendarConnectionStatus,
  UpcomingCalendarEvent,
} from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';

// Desktop's home-screen teaser deliberately caps at 3 events - this is a whole screen
// dedicated to calendar browsing (and scrolls), so a more generous cap makes sense here.
// Not a "must fit on one screen" constraint, just a sane ceiling.
const UPCOMING_EVENTS_LIMIT = 20;

export type ProviderKey = 'google' | 'microsoft';

export const PROVIDERS: Record<ProviderKey, { label: string; service: typeof calendarService }> = {
  google: { label: 'Google Calendar', service: calendarService },
  microsoft: { label: 'Outlook Calendar', service: microsoftCalendarService },
};

function formatEventTime(startIso: string): string {
  const start = new Date(startIso);
  if (isToday(start)) return `Today · ${format(start, 'h:mm a')}`;
  if (isTomorrow(start)) return `Tomorrow · ${format(start, 'h:mm a')}`;
  return format(start, 'EEE, MMM d · h:mm a');
}

function openExternalLink(url: string) {
  invoke('open_external_url', { url }).catch((err) => console.error('Error opening link:', err));
}

interface ProviderRowProps {
  providerKey: ProviderKey;
  onStatusChange: (key: ProviderKey, status: CalendarConnectionStatus | null) => void;
}

export function ProviderRow({ providerKey, onStatusChange }: ProviderRowProps) {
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

  const handleDisconnect = async () => {
    if (!window.confirm(`Disconnect ${label}? This removes the stored connection.`)) return;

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
        <div className="truncate text-[16.5px] font-semibold tracking-[-0.01em] text-foreground">
          {label}
        </div>
        <div className="mono-label mt-[3px] text-muted-foreground">
          {loading ? 'Loading…' : status ? `Connected as ${status.email}` : 'Not connected'}
        </div>
      </div>
      <button
        type="button"
        disabled={loading || working}
        onClick={status ? handleDisconnect : handleConnect}
        className="mono-label shrink-0 rounded-full px-3 py-[7px] text-accent active:bg-muted disabled:opacity-60"
      >
        {working ? 'Working…' : status ? 'Disconnect' : 'Connect'}
      </button>
    </div>
  );
}

/**
 * The iPhone Calendar screen: connect Google/Outlook calendars and see upcoming meetings.
 * Renders no header of its own - IosTopNav supplies the back button + "Calendar" title for
 * this route (see ROUTE_TITLES), avoiding the duplicate-title issue this shell already hit
 * once elsewhere.
 */
export function IosCalendarScreen() {
  const [statuses, setStatuses] = useState<Record<ProviderKey, CalendarConnectionStatus | null>>({
    google: null,
    microsoft: null,
  });
  const [events, setEvents] = useState<UpcomingCalendarEvent[]>([]);
  const [loadingEvents, setLoadingEvents] = useState(false);

  const [checkedProviders, setCheckedProviders] = useState<Set<ProviderKey>>(new Set());

  const handleStatusChange = useCallback(
    (key: ProviderKey, status: CalendarConnectionStatus | null) => {
      setStatuses((prev) => ({ ...prev, [key]: status }));
      setCheckedProviders((prev) => new Set(prev).add(key));
    },
    [],
  );

  const googleConnected = !!statuses.google;
  const microsoftConnected = !!statuses.microsoft;
  const anyConnected = googleConnected || microsoftConnected;
  // Until both providers report in, keep the connect rows mounted so they can check status.
  // Once we know, a connected calendar is managed from Settings > Integrations instead -
  // this screen only needs to offer connecting when nothing is connected yet.
  const allChecked = checkedProviders.size === 2;
  const showConnectSection = !allChecked || !anyConnected;

  useEffect(() => {
    if (!anyConnected) {
      setEvents([]);
      return;
    }

    let cancelled = false;
    setLoadingEvents(true);

    (async () => {
      try {
        const [googleEvents, microsoftEvents] = await Promise.all([
          googleConnected
            ? calendarService.getUpcomingEvents(UPCOMING_EVENTS_LIMIT).catch(() => [])
            : Promise.resolve([]),
          microsoftConnected
            ? microsoftCalendarService.getUpcomingEvents(UPCOMING_EVENTS_LIMIT).catch(() => [])
            : Promise.resolve([]),
        ]);
        if (cancelled) return;

        const merged = [...googleEvents, ...microsoftEvents]
          .sort((a, b) => new Date(a.start).getTime() - new Date(b.start).getTime())
          .slice(0, UPCOMING_EVENTS_LIMIT);
        setEvents(merged);
      } catch (err) {
        console.error('Error loading upcoming calendar events:', err);
      } finally {
        if (!cancelled) setLoadingEvents(false);
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [googleConnected, microsoftConnected, anyConnected]);

  return (
    <div className="flex-1 pb-6">
      <div className={showConnectSection ? undefined : 'hidden'}>
        <div className="mono-label px-5 pb-2 pt-5 text-muted-foreground">Calendars</div>
        <ProviderRow providerKey="google" onStatusChange={handleStatusChange} />
        <ProviderRow providerKey="microsoft" onStatusChange={handleStatusChange} />
      </div>

      <div className="mono-label border-t border-border px-5 pb-2 pt-6 text-muted-foreground">
        Upcoming
      </div>
      {!anyConnected ? (
        <p className="border-t border-border px-5 py-8 text-center text-sm text-muted-foreground">
          Connect a calendar above to see upcoming meetings here.
        </p>
      ) : loadingEvents ? (
        <p className="border-t border-border px-5 py-8 text-center text-sm text-muted-foreground">
          Loading…
        </p>
      ) : events.length === 0 ? (
        <p className="border-t border-border px-5 py-8 text-center text-sm text-muted-foreground">
          No upcoming meetings in the next 2 weeks.
        </p>
      ) : (
        events.map((event, index) => (
          <div key={`${event.start}-${index}`} className="border-t border-border px-5 py-[14px]">
            <div className="flex items-center justify-between gap-3">
              <span className="min-w-0 flex-1 truncate text-[16px] font-semibold tracking-[-0.01em] text-foreground">
                {event.summary || 'Untitled event'}
              </span>
              <span className="mono-label shrink-0 text-muted-foreground">
                {formatEventTime(event.start)}
              </span>
            </div>
            {(event.meeting_link || event.calendar_link) && (
              <div className="mt-[7px] flex items-center gap-4">
                {event.meeting_link && (
                  <button
                    type="button"
                    onClick={() => openExternalLink(event.meeting_link!)}
                    className="flex items-center gap-1 text-[13px] font-medium text-accent"
                  >
                    <Video className="h-3.5 w-3.5" strokeWidth={1.8} />
                    Join
                  </button>
                )}
                {event.calendar_link && (
                  <button
                    type="button"
                    onClick={() => openExternalLink(event.calendar_link!)}
                    className="flex items-center gap-1 text-[13px] text-muted-foreground"
                  >
                    <ExternalLink className="h-3.5 w-3.5" strokeWidth={1.8} />
                    View
                  </button>
                )}
              </div>
            )}
          </div>
        ))
      )}
    </div>
  );
}
