'use client';

import React, { useEffect } from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';
import { BackLink } from '@/components/settings/rows';
import {
  settingsCrumb,
  settingsGroupOf,
  settingsLabel,
  settingsParentOf,
  settingsRows,
  type SettingsKey,
} from '@/components/settings/model';
import { Switch } from '@/components/ui/switch';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';
import { useAnnounce } from '@/components/settings/useAnnounce';
import { useSettingsSummary, type SettingsSummary } from '@/components/settings/useSettingsSummary';
import { deskReducedTransparency, deskToolbar } from './deskUi';

/** Typing in a field, or a dialog over Settings: Esc belongs to them. */
function escapeBelongsElsewhere(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  const typing = !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName));
  return typing || document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
}

/** The grey line under a nav item's label: what the row is set to. */
function valueOf(key: SettingsKey, summary: SettingsSummary): string {
  switch (key) {
    case 'language':
      return summary.language;
    case 'destinations':
      return summary.destinations;
    case 'calendar':
      return summary.calendar;
    case 'privacy':
      return summary.privacy;
    case 'cloud':
      return summary.cloud;
    case 'processOn':
      return summary.processOn;
    default:
      return '';
  }
}

const NAV_ITEM =
  'block w-full rounded-[11px] border-[0.5px] px-3 py-2.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * Settings on iPad and Mac (design handoff v5, "Settings replaces the reading pane"): a 62 px
 * glass header with Done, a 246 px list of the rows, and the page beside it. The rows are the
 * phone's: Language, Where outcomes go, Calendar, Announce before recording (a switch that also
 * opens General, where Appearance and Reminders are), Privacy, Skjald Cloud while its flag is
 * on, and on desktop Developer. A sub-page keeps Privacy selected and shows a "‹ Privacy" link
 * above it. Which page is showing is the router's (components/settings/SettingsRouter); Done
 * and Esc call `onClose`.
 */
export function DeskSettings({
  page,
  onOpen,
  onClose,
  device,
}: {
  page: SettingsKey;
  onOpen: (key: SettingsKey) => void;
  onClose: () => void;
  device: DeviceKind;
}) {
  const summary = useSettingsSummary(page);
  const { announce, setAnnounce } = useAnnounce();
  const rows = settingsRows(device);
  const parent = settingsParentOf(page);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && !escapeBelongsElsewhere(e.target)) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-paper animate-in fade-in duration-200">
      <div className={`${deskToolbar} ${deskReducedTransparency}`}>
        <div className="text-[15.5px] font-semibold tracking-[-0.015em] text-fg">Settings</div>
        <div className="font-mono text-[10.5px] uppercase tracking-[0.1em] text-dim">{settingsCrumb(page)}</div>
        <button
          type="button"
          onClick={onClose}
          className="glass press relative ml-auto h-[34px] px-4 text-[13.5px] font-semibold text-cyan before:absolute before:inset-x-0 before:-inset-y-[5px] before:content-[''] hover:border-cyan/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          Done
        </button>
      </div>

      <div className="flex min-h-0 flex-1">
        <nav aria-label="Settings" className="w-[246px] shrink-0 overflow-y-auto border-r-[0.5px] border-rule px-3 pb-6 pt-3.5">
          {rows.map((row) => {
            const on = row.key === settingsGroupOf(page);
            if (row.kind === 'toggle') {
              // The label opens General; the switch is the setting itself.
              return (
                <div
                  key={row.key}
                  className={`mb-[3px] rounded-[11px] border-[0.5px] transition-colors ${
                    on ? 'border-glass-edge bg-seg-on shadow-row-selected' : 'border-transparent hover:bg-hover'
                  }`}
                >
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => onOpen(row.key)}
                      aria-current={on ? 'page' : undefined}
                      className="min-w-0 flex-1 rounded-[11px] px-3 py-2.5 text-left text-[14px] font-semibold tracking-[-0.01em] text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      {row.label}
                    </button>
                    <Switch
                      size="md"
                      aria-label={row.label}
                      checked={announce ?? true}
                      onCheckedChange={(next) => void setAnnounce(next)}
                      disabled={announce === null}
                      className="mr-3"
                    />
                  </div>
                </div>
              );
            }
            return (
              <button
                key={row.key}
                type="button"
                onClick={() => onOpen(row.key)}
                aria-current={on ? 'page' : undefined}
                className={`mb-[3px] ${NAV_ITEM} ${
                  on ? 'border-glass-edge bg-seg-on shadow-row-selected' : 'border-transparent hover:bg-hover'
                }`}
              >
                <span className="block text-[14px] font-semibold tracking-[-0.01em] text-fg">{row.label}</span>
                {valueOf(row.key, summary) && (
                  <span className="mt-0.5 block text-[12.5px] leading-[1.35] text-ink-muted">{valueOf(row.key, summary)}</span>
                )}
              </button>
            );
          })}
        </nav>

        <div key={page} className="min-w-0 flex-1 overflow-y-auto px-[30px] pb-[60px] pt-[26px]">
          <div className="max-w-[620px]">
            {parent && <BackLink label={settingsLabel(parent)} onClick={() => onOpen(parent)} />}
            <SettingsPageView page={page} />
            <SettingsFooter device={device} record={summary.record} className="mt-4 border-t border-rule pt-4" />
          </div>
        </div>
      </div>
    </div>
  );
}
