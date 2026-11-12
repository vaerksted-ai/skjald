'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { readPinnedSummaryLanguageDefault } from '@/lib/summary-language-preferences';
import { labelForCode } from '@/lib/summary-languages';
import { appleCalendarConnected, appleCalendarService } from '@/services/appleCalendarService';
import { calendarService } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { privacyService, type ProcessingRecord } from '@/services/privacyService';
import { sessionService, type RetentionPeriod } from '@/services/sessionService';
import { processOnService } from '@/services/processOnService';
import { calendarValue, cloudValue, destinationsValue, languageValue, privacyValue, processOnValue, type SettingsKey } from './model';
import { useTheme } from '@/components/ThemeProvider';
import { usePlan } from './plan/PlanProvider';
import { useCloudStatus } from '@/services/cloudService';
import { cloudConnectionLine } from '@/lib/cloudState';
import { permissionService } from '@/services/permissionService';
import { SETTINGS_FLAGS } from './model';

export interface SettingsSummary {
  /** "Dark", "Light" or "System". */
  theme: string;
  language: string;
  destinations: string;
  calendar: string;
  privacy: string;
  cloud: string;
  /** "Not signed in", or the plan. */
  account: string;
  /** "Allowed" or "Needs access" for the microphone; empty until read. */
  permissions: string;
  /** "Device" or "Cloud". */
  processOn: string;
  /** What this device does with the data, for the footer's promise; null until it has answered. */
  record: ProcessingRecord | null;
}

const EMPTY = { destinations: '', calendar: '', privacy: '', processOn: processOnValue(null) };

/**
 * The grey values at the right of the list's rows. Read again whenever the page changes, so
 * a switch turned on in "Where outcomes go" shows in the list when the person is back.
 */
// The last answer, kept across Settings pages so a page opens with the list's values at once.
let lastValues: typeof EMPTY | null = null;
let lastRecord: ProcessingRecord | null = null;

export function useSettingsSummary(page: SettingsKey | null): SettingsSummary {
  const { plan } = usePlan();
  const { preference } = useTheme();
  const cloudStatus = useCloudStatus(SETTINGS_FLAGS.skjaldCloud);
  const [permissions, setPermissions] = useState('');
  useEffect(() => {
    permissionService
      .getMicrophone()
      .then((m) => setPermissions(m === 'authorized' ? 'Allowed' : 'Needs access'))
      .catch(() => {});
  }, [page]);
  const [values, setValues] = useState(lastValues ?? EMPTY);
  // Read from storage on each page change: another hook instance may have pinned a language.
  const [pinned, setPinned] = useState<string | null>(null);
  const [record, setRecord] = useState<ProcessingRecord | null>(lastRecord);

  useEffect(() => {
    let cancelled = false;
    setPinned(readPinnedSummaryLanguageDefault());
    // Seven calls (calendars, destinations, retention...) per page change made every hop in
    // Settings wait. Once there is an answer, only the list itself (no page open) asks again,
    // which is where a page's changes show.
    if (page !== null && lastValues) return;
    (async () => {
      const [destinations, google, microsoft, apple, retention, processing, processOn] = await Promise.all([
        sessionService.listDestinations().catch(() => null),
        calendarService.getStatus().catch(() => null),
        microsoftCalendarService.getStatus().catch(() => null),
        appleCalendarService.status(),
        invoke<{ settings: { audio: RetentionPeriod } }>('api_get_retention').catch(() => null),
        privacyService.getProcessingRecord().catch(() => null),
        processOnService.get().catch(() => null),
      ]);
      if (cancelled) return;
      const next = {
        destinations: destinations ? destinationsValue(destinations) : '',
        calendar: calendarValue([appleCalendarConnected(apple) ? 'Apple' : '', google ? 'Google' : '', microsoft ? 'Outlook' : ''].filter(Boolean)),
        privacy: retention ? privacyValue(retention.settings.audio) : '',
        processOn: processOnValue(processOn?.chosen ?? null),
      };
      lastValues = next;
      lastRecord = processing;
      setValues(next);
      setRecord(processing);
    })();
    return () => {
      cancelled = true;
    };
  }, [page]);

  return { theme: preference.charAt(0).toUpperCase() + preference.slice(1), language: languageValue(pinned, labelForCode), cloud: cloudValue(plan), account: cloudStatus.status ? cloudConnectionLine(cloudStatus.status) : '', permissions, record, ...values };
}

/** The grey value at the right of a list row. */
export function settingsRowValue(key: SettingsKey, summary: SettingsSummary): string {
  switch (key) {
    case 'appearance':
      return summary.theme;
    case 'calendar':
      return summary.calendar;
    case 'destinations':
      return summary.destinations;
    case 'account':
      return summary.account;
    case 'permissions':
      return summary.permissions;
    case 'cloud':
      return summary.processOn;
    case 'privacy':
      return summary.privacy;
    default:
      return '';
  }
}
