'use client';

import React, { useEffect } from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';
import { BackLink } from '@/components/settings/rows';
import {
  settingsCrumb,
  settingsGroupOf,
  settingsLabel,
  settingsParentOf,
  settingsSections,
  type SettingsKey,
} from '@/components/settings/model';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';
import { useSettingsFlags } from '@/components/settings/useSettingsFlags';
import { settingsRowValue, useSettingsSummary } from '@/components/settings/useSettingsSummary';
import { deskReducedTransparency, deskToolbar } from './deskUi';

/** Typing in a field, or a dialog over Settings: Esc belongs to them. */
function escapeBelongsElsewhere(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  const typing = !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName));
  return typing || document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
}

const NAV_ITEM =
  'block w-full rounded-[11px] border-[0.5px] px-3 py-2.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * Settings on iPad and Mac (design handoff v5, "Settings replaces the reading pane"): a 62 px
 * glass header with Done, a 246 px list of the rows, and the page beside it. The rows are the
 * phone's, under the same mono headings (Recording, Connections, Data, Devices). A sub-page keeps Privacy selected and shows a "‹ Privacy" link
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
  const flags = useSettingsFlags();
  const sections = settingsSections(device, flags);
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
        <div className="text-[0.9688rem] font-semibold tracking-[-0.015em] text-fg">Settings</div>
        <div className="font-mono text-[0.75rem] uppercase tracking-[0.1em] text-dim">{settingsCrumb(page)}</div>
        <button
          type="button"
          onClick={onClose}
          className="glass press relative ml-auto min-h-[34px] py-1 px-4 text-[0.8438rem] font-semibold text-cyan before:absolute before:inset-x-0 before:-inset-y-[5px] before:content-[''] hover:border-cyan/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          Done
        </button>
      </div>

      <div className="flex min-h-0 flex-1">
        <nav aria-label="Settings" className="w-[210px] shrink-0 overflow-y-auto border-r-[0.5px] border-rule px-3 pb-6 pt-3.5">
          {sections.map(({ section, rows }) => (
            <div key={section} className="mb-3">
              <div className="px-3 pb-1.5 pt-2 font-mono text-eyebrow uppercase text-dim">{section}</div>
              {rows.map((row) => {
                const on = row.key === settingsGroupOf(page);
                const value = settingsRowValue(row.key, summary);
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
                    <span className="block text-[0.875rem] font-semibold tracking-[-0.01em] text-fg">{row.label}</span>
                    {value && <span className="mt-0.5 block text-[0.7812rem] leading-[1.35] text-ink-muted">{value}</span>}
                  </button>
                );
              })}
            </div>
          ))}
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
