'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { deviceWordNow } from '@/hooks/usePlatform';
import { appleCalendarConnected, appleCalendarProblem, appleCalendarService, type AppleCalendarStatus } from '@/services/appleCalendarService';
import { calendarService, CalendarConnectionStatus } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { ConfirmDialog } from './settings/ConfirmDialog';
import { calendarNote, groupCalendarsBySource, type AppleCalendar } from '@/lib/appleCalendars';
import { ButtonRow, SettingsCard, SettingsEyebrow, SwitchRow } from './settings/rows';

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

/**
 * The calendars already on this device (EventKit): no sign-in. The system owns the permission, so once
 * it is refused only the system settings can change it; "turning off" here just stops Skjald reading it.
 */
function AppleCalendarRow() {
  const [status, setStatus] = useState<AppleCalendarStatus | null>(null);
  const [working, setWorking] = useState(false);

  const load = useCallback(() => appleCalendarService.status().then(setStatus), []);
  useEffect(() => {
    void load();
  }, [load]);

  if (!status?.supported) return null;
  const connected = appleCalendarConnected(status);
  const device = deviceWordNow();
  const isMac = device === 'Mac';
  const problem = appleCalendarProblem(status, device);
  const needsSettings = status.state === 'denied' || status.state === 'restricted' || status.state === 'write_only';

  const act = async () => {
    setWorking(true);
    try {
      if (needsSettings) {
        if (isMac) await invoke('open_system_settings', { preferencePane: 'Privacy_Calendars' });
        else await invoke('open_external_url', { url: 'app-settings:' });
      } else if (connected) {
        await appleCalendarService.disconnect();
      } else {
        await appleCalendarService.connect();
      }
      await load();
    } catch (err) {
      console.error('Apple Calendar:', err);
      toast.error('Could not change Apple Calendar', { description: String(err) });
    } finally {
      setWorking(false);
    }
  };

  const idle = status.state === 'not_determined' ? 'Allow' : 'Turn on';
  return (
    <ButtonRow
      title="Apple Calendar"
      description={
        problem ??
        (connected
          ? `On. Every calendar on this ${device}, read here and nowhere else.`
          : `Uses the calendars already on this ${device}. No sign-in.`)
      }
      actionLabel={working ? 'Working…' : needsSettings ? 'Open Settings' : connected ? 'Turn off' : idle}
      disabled={working}
      onAction={act}
    />
  );
}

/**
 * Which of the device's calendars count for Home and reminders. Subscribed and birthday calendars
 * start off; a toggle is the person's explicit choice and always wins. Shown while Apple Calendar is on.
 */
function AppleCalendarsCard() {
  const [status, setStatus] = useState<AppleCalendarStatus | null>(null);
  const [calendars, setCalendars] = useState<AppleCalendar[]>([]);

  const load = useCallback(async () => {
    const next = await appleCalendarService.status();
    setStatus(next);
    setCalendars(appleCalendarConnected(next) ? await appleCalendarService.calendars() : []);
  }, []);
  useEffect(() => {
    void load();
    const reload = () => void load();
    window.addEventListener('skjald:calendar-changed', reload);
    return () => window.removeEventListener('skjald:calendar-changed', reload);
  }, [load]);

  if (!appleCalendarConnected(status) || calendars.length === 0) return null;
  const device = deviceWordNow();

  const toggle = async (calendar: AppleCalendar, included: boolean) => {
    setCalendars((current) => current.map((c) => (c.id === calendar.id ? { ...c, included } : c)));
    try {
      await appleCalendarService.setCalendarIncluded(calendar.id, included);
    } catch (err) {
      console.error('Apple Calendar:', err);
      toast.error('Could not change that calendar', { description: String(err) });
      void load();
    }
  };

  return (
    <SettingsCard
      title="Calendars to use"
      description={`Pick the calendars on this ${device} that count for Home and meeting reminders. Events marked free, all-day, cancelled or declined are always skipped.`}
    >
      {groupCalendarsBySource(calendars).map((group) => (
        <div key={group.source}>
          <SettingsEyebrow className="pt-4 text-dim">{group.source}</SettingsEyebrow>
          <div className="divide-y divide-rule">
            {group.calendars.map((calendar) => (
              <SwitchRow
                key={calendar.id}
                title={calendar.title}
                description={calendarNote(calendar.kind) ?? undefined}
                checked={calendar.included}
                onCheckedChange={(on) => void toggle(calendar, on)}
              />
            ))}
          </div>
        </div>
      ))}
    </SettingsCard>
  );
}

/** Settings > Meetings > "Calendars" (prototype `connections`): Google and Outlook, connect or disconnect. */
export function CalendarSettings() {
  return (
    <>
    <SettingsCard
      title="Calendars"
      description="Titles and attendees inside a meeting's recorded window are read live to suggest speaker names. Nothing is stored unless you apply a suggestion."
    >
      <AppleCalendarRow />
      <CalendarRow provider="google" />
      <CalendarRow provider="microsoft" />
    </SettingsCard>
    <AppleCalendarsCard />
    </>
  );
}
