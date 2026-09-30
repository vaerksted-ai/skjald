'use client';

import { useEffect, useMemo, useRef } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { DeviceKind } from '@/hooks/usePlatform';
import { settingsGroups, settingsLabel, settingsParentOf, type SettingsKey } from '@/components/settings/model';
import { usePlan } from '@/components/settings/plan/PlanProvider';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';

/**
 * Settings on iPhone (design handoff v4, screen 7): a list of the six groups,
 * each a label over a one-line description; a group opens its page, and a
 * sub-page goes back to its group. The same model and pages as iPad and Mac
 * (components/settings), one column. Draws its own glass back button and
 * title, so IosTopNav steps aside on these routes.
 *
 * `page` null is the list. Back leaves Settings from the list, goes to the
 * list from a group, and to the group from a sub-page.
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
  const { plan } = usePlan();
  const groups = useMemo(() => settingsGroups(device, plan), [device, plan]);
  const root = useRef<HTMLDivElement>(null);

  // The shell's <main> scrolls; a new page starts at its top.
  useEffect(() => {
    root.current?.closest('main')?.scrollTo({ top: 0 });
  }, [page]);

  const goBack = () => (page ? onOpen(settingsParentOf(page)) : onClose());

  return (
    <div ref={root} className="flex-1 animate-in fade-in duration-200">
      <header
        className="scroll-edge-top sticky top-0 z-20 px-4 pb-[18px]"
        style={{ paddingTop: 'calc(env(safe-area-inset-top) + 8px)' }}
      >
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            onClick={goBack}
            aria-label="Back"
            className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-ink"
          >
            <ChevronLeft aria-hidden className="h-[19px] w-[19px]" strokeWidth={1.9} />
          </button>
          <h1 className="min-w-0 flex-1 truncate text-[16px] font-semibold tracking-[-0.015em] text-ink">
            {page ? settingsLabel(page) : 'Settings'}
          </h1>
        </div>
      </header>

      {page ? (
        <div className="px-4 pb-10 pt-1.5">
          <SettingsPageView page={page} />
        </div>
      ) : (
        <div className="px-4 pb-10">
          <nav aria-label="Settings">
            {groups.map((group) => (
              <button
                key={group.key}
                type="button"
                onClick={() => onOpen(group.key)}
                className="flex min-h-[62px] w-full items-center gap-3 border-b border-hairline px-0.5 py-3 text-left transition-colors active:bg-surface/70"
              >
                <span className="min-w-0 flex-1">
                  <span className="block text-[16px] font-semibold text-ink">{group.label}</span>
                  <span className="mt-[3px] block text-[14px] leading-[1.4] text-ink-secondary">
                    {group.description}
                  </span>
                </span>
                <ChevronRight aria-hidden className="h-[17px] w-[17px] shrink-0 text-ink-muted" strokeWidth={2} />
              </button>
            ))}
          </nav>
          <SettingsFooter device={device} className="pt-[22px] text-[10.5px]" />
        </div>
      )}
    </div>
  );
}
