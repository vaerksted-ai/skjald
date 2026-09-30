'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { readPinnedSummaryLanguageDefault } from '@/lib/summary-language-preferences';
import { labelForCode } from '@/lib/summary-languages';
import { calendarService } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { privacyService, type ProcessingRecord } from '@/services/privacyService';
import { sessionService, type RetentionPeriod } from '@/services/sessionService';
import { processOnService } from '@/services/processOnService';
import { calendarValue, cloudValue, destinationsValue, languageValue, privacyValue, processOnValue, type SettingsKey } from './model';
import { usePlan } from './plan/PlanProvider';

export interface SettingsSummary {
  language: string;
  destinations: string;
  calendar: string;
  privacy: string;
  cloud: string;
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
export function useSettingsSummary(page: SettingsKey | null): SettingsSummary {
  const { plan } = usePlan();
  const [values, setValues] = useState(EMPTY);
  // Read from storage on each page change: another hook instance may have pinned a language.
  const [pinned, setPinned] = useState<string | null>(null);
  const [record, setRecord] = useState<ProcessingRecord | null>(null);

  useEffect(() => {
    let cancelled = false;
    setPinned(readPinnedSummaryLanguageDefault());
    (async () => {
      const [destinations, google, microsoft, retention, processing, processOn] = await Promise.all([
        sessionService.listDestinations().catch(() => null),
        calendarService.getStatus().catch(() => null),
        microsoftCalendarService.getStatus().catch(() => null),
        invoke<{ settings: { audio: RetentionPeriod } }>('api_get_retention').catch(() => null),
        privacyService.getProcessingRecord().catch(() => null),
        processOnService.get().catch(() => null),
      ]);
      if (cancelled) return;
      setValues({
        destinations: destinations ? destinationsValue(destinations) : '',
        calendar: calendarValue([google ? 'Google' : '', microsoft ? 'Outlook' : ''].filter(Boolean)),
        privacy: retention ? privacyValue(retention.settings.audio) : '',
        processOn: processOnValue(processOn?.chosen ?? null),
      });
      setRecord(processing);
    })();
    return () => {
      cancelled = true;
    };
  }, [page]);

  return { language: languageValue(pinned, labelForCode), cloud: cloudValue(plan), record, ...values };
}
