'use client';

import { useEffect, useRef } from 'react';
import { ChevronLeft } from 'lucide-react';
import { deviceWordNow, type DeviceKind } from '@/hooks/usePlatform';
import { SettingsCard, ValueRow } from '@/components/settings/rows';
import { settingsParentOf, settingsSections, settingsTitle, type SettingsKey } from '@/components/settings/model';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';
import { settingsRowValue, useSettingsSummary } from '@/components/settings/useSettingsSummary';
import { IosSheet } from './IosSheet';

/**
 * Settings on iPhone (design handoff v5, "More screens"): a glass sheet with the rows of the
 * list (Language, Where outcomes go, Calendar, Announce before recording as a switch, Privacy,
 * Skjald Cloud while its flag is on), Appearance and Reminders under them, and the footer. A
 * row opens its page full screen with a glass back button; Privacy opens "Remove a person" and
 * the processing record from its own rows. The same model and pages as iPad and Mac
 * (components/settings), one column. Draws its own back button and title, so IosTopNav steps
 * aside on these routes.
 *
 * `page` null is the sheet. Back leaves Settings from the sheet and goes to the sheet from a
 * page, or to Privacy from one of its sub-pages.
 */
export function IosSettingsScreen({
  page,
  onOpen,
  onClose,
  device,
}: {
  page: SettingsKey | null;
  onOpen: (key: SettingsKey | null) => void;
  onClose: () => void;
  device: DeviceKind;
}) {
  const summary = useSettingsSummary(page);
  const sections = settingsSections(device);
  const root = useRef<HTMLDivElement>(null);

  // The shell's <main> scrolls; a new page starts at its top.
  useEffect(() => {
    root.current?.closest('main')?.scrollTo({ top: 0 });
  }, [page]);

  if (page === null) {
    return (
      <div ref={root} className="fixed inset-0 z-30 bg-page">
        <IosSheet open onClose={onClose} label="Settings">
          <div
            className="max-h-[calc(100dvh-96px)] overflow-y-auto overflow-x-hidden overscroll-contain"
            style={{ scrollbarWidth: 'none' }}
          >
            <div className="pb-5">
              <h1 className="text-[22px] font-bold leading-[1.1] tracking-[-0.02em] text-fg">Settings</h1>
              <div className="mt-[5px] font-mono text-eyebrow uppercase text-dim">On this {deviceWordNow()}</div>
            </div>
            {sections.map(({ section, rows }) => (
              <div key={section} className="mb-4">
                <div className="pb-1.5 font-mono text-eyebrow uppercase text-dim">{section}</div>
                <SettingsCard>
                  {rows.map((row) => (
                    <ValueRow
                      key={row.key}
                      title={row.label}
                      value={settingsRowValue(row.key, summary)}
                      onPress={() => onOpen(row.key)}
                    />
                  ))}
                </SettingsCard>
              </div>
            ))}
            <SettingsFooter device={device} record={summary.record} className="border-t border-rule pt-4" />
          </div>
        </IosSheet>
      </div>
    );
  }

  const goBack = () => onOpen(settingsParentOf(page));

  return (
    <div ref={root} className="min-w-0 flex-1 animate-in fade-in duration-200">
      <header
        className="scroll-edge-top sticky top-0 z-20 px-4 pb-[18px]"
        style={{ paddingTop: 'calc(env(safe-area-inset-top) + 8px)' }}
      >
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={goBack}
            aria-label="Back"
            className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-cyan"
          >
            <ChevronLeft aria-hidden className="h-[19px] w-[19px]" strokeWidth={2.2} />
          </button>
          <h1 className="min-w-0 flex-1 truncate text-[20px] font-bold tracking-[-0.025em] text-fg">{settingsTitle(page)}</h1>
        </div>
      </header>

      <div className="animate-fade px-7 pb-[60px] pt-3">
        <SettingsPageView page={page} />
      </div>
    </div>
  );
}
