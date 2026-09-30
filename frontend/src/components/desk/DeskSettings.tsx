'use client';

import React, { useEffect, useMemo } from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';
import { BackLink } from '@/components/settings/rows';
import {
  settingsCrumb,
  settingsGroupOf,
  settingsGroups,
  settingsLabel,
  settingsParentOf,
  type SettingsKey,
} from '@/components/settings/model';
import { usePlan } from '@/components/settings/plan/PlanProvider';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';
import { deskReducedTransparency, deskToolbar } from './deskUi';

/** Typing in a field, or a dialog over Settings: Esc belongs to them. */
function escapeBelongsElsewhere(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  const typing = !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName));
  return typing || document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
}

/**
 * Settings on iPad and Mac (design handoff v4, "Settings replaces the reading
 * pane"): a 62 px glass header with Done, a 246 px list of the six groups, and
 * the page beside it. A sub-page keeps its group selected and shows a
 * "‹ Parent" link above its cards. Which page is showing is the router's
 * (components/settings/SettingsRouter); Done and Esc call `onClose`.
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
  const { plan } = usePlan();
  const groups = useMemo(() => settingsGroups(device, plan), [device, plan]);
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
        <div className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink">Settings</div>
        <div className="font-mono text-[10.5px] uppercase tracking-[0.1em] text-ink-muted">{settingsCrumb(page)}</div>
        <button
          type="button"
          onClick={onClose}
          className="press relative ml-auto h-[34px] rounded-[11px] bg-ink px-4 text-[13.5px] font-semibold text-paper shadow-[inset_0_1px_0_rgba(255,255,255,0.22)] transition-colors before:absolute before:inset-x-0 before:-inset-y-[5px] before:content-[''] hover:bg-ink-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
        >
          Done
        </button>
      </div>

      <div className="flex min-h-0 flex-1">
        <nav
          aria-label="Settings"
          className="w-[246px] shrink-0 overflow-y-auto border-r-[0.5px] border-ink/[0.12] bg-surface/40 px-3 pb-6 pt-3.5"
        >
          {groups.map((group) => {
            const on = group.key === settingsGroupOf(page);
            return (
              <button
                key={group.key}
                type="button"
                onClick={() => onOpen(group.key)}
                aria-current={on ? 'page' : undefined}
                className={`mb-[3px] block w-full rounded-[11px] border-[0.5px] px-3 py-2.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${
                  on
                    ? 'border-ink/[0.14] bg-lift/[0.82] shadow-[0_2px_8px_rgba(32,31,27,0.08),inset_0_1px_0_rgba(255,255,255,0.9)]'
                    : 'border-transparent hover:bg-lift/[0.55]'
                }`}
              >
                <span className="block text-[14px] font-semibold tracking-[-0.01em] text-ink">{group.label}</span>
                <span className="mt-0.5 block text-[12.5px] leading-[1.35] text-ink-secondary">
                  {group.description}
                </span>
              </button>
            );
          })}
        </nav>

        <div key={page} className="min-w-0 flex-1 overflow-y-auto px-[30px] pb-[60px] pt-[26px]">
          <div className="max-w-[620px]">
            {parent && <BackLink label={settingsLabel(parent)} onClick={() => onOpen(parent)} />}
            <SettingsPageView page={page} />
            <SettingsFooter device={device} className="mt-4 border-t border-hairline pt-1.5" />
          </div>
        </div>
      </div>
    </div>
  );
}
