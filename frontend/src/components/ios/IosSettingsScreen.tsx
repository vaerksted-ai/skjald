'use client';

import { useEffect, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { X } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { ChevronLeft } from 'lucide-react';
import { haptic } from '@/lib/haptics';
import type { DeviceKind } from '@/hooks/usePlatform';
import { SettingsCard, ValueRow } from '@/components/settings/rows';
import { settingsParentOf, settingsSections, settingsTitle, type SettingsKey } from '@/components/settings/model';
import { SettingsFooter } from '@/components/settings/SettingsFooter';
import { SettingsPageView } from '@/components/settings/SettingsPageView';
import { useSettingsFlags } from '@/components/settings/useSettingsFlags';
import { settingsRowValue, useSettingsSummary } from '@/components/settings/useSettingsSummary';
import { usePlan } from '@/components/settings/plan/PlanProvider';
import { settingsPlanLine } from '@/components/settings/plan';

/**
 * The sheet's header (v5.1): an avatar circle, the title and a mono plan line, "Free · 12
 * meetings" or "Skjald Cloud · 12 meetings". There is no account, so the circle is the app's
 * own initial rather than a person's, and the count is this device's.
 */
function SheetHeader({ onUpgrade, onClose }: { onUpgrade: (() => void) | null; onClose: () => void }) {
  const { plan } = usePlan();
  const [meetings, setMeetings] = useState<number | null>(null);
  useEffect(() => {
    invoke<{ sessions: number }>('api_get_storage')
      .then((storage) => setMeetings(storage.sessions))
      .catch(() => setMeetings(null));
  }, []);
  return (
    <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2 pb-5">
      <span
        aria-hidden
        className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-sunset text-[length:min(1.125rem,22px)] font-bold text-on-sunset"
      >
        S
      </span>
      <div className="min-w-[4.25rem] flex-1">
        <h1 className="text-[length:min(1.375rem,34px)] font-bold leading-[1.1] tracking-[-0.02em] text-fg">Settings</h1>
        <div className="mt-[5px] font-mono text-eyebrow uppercase text-dim">
          {settingsPlanLine(plan?.plan ?? 'free', meetings)}
        </div>
      </div>
      {onUpgrade && (
        <button
          type="button"
          onClick={onUpgrade}
          className="press ml-auto min-h-11 shrink-0 rounded-full bg-sunset-deep px-4 text-[0.875rem] font-semibold text-on-sunset shadow-pill"
        >
          Upgrade
        </button>
      )}
      <button
        type="button"
        onClick={onClose}
        aria-label="Close settings"
        className={`glass press flex h-11 w-11 shrink-0 items-center justify-center text-cyan ${onUpgrade ? '' : 'ml-auto'}`}
      >
        <X aria-hidden className="h-[18px] w-[18px]" strokeWidth={2.2} />
      </button>
    </div>
  );
}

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
  const { plan } = usePlan();
  const flags = useSettingsFlags();
  const sections = settingsSections(device, flags);
  const root = useRef<HTMLDivElement>(null);
  const pageScroll = useRef<HTMLDivElement>(null);

  // The page that was open last, so it can finish sliding out after `page` is already null.
  const lastPage = useRef<SettingsKey | null>(page);
  if (page !== null) lastPage.current = page;
  const shownPage = page ?? lastPage.current;

  // Moving between a page and its sub-page keeps the overlay; its content starts at the top.
  useEffect(() => {
    pageScroll.current?.scrollTo({ top: 0 });
  }, [page]);

  const goBack = () => onOpen(page === null ? null : settingsParentOf(page));

  // A drawer from the right over a dimmed Home. Closing slides it out first and only then leaves
  // the route, so the screen behind is never uncovered mid-gesture. A page is pushed over the
  // drawer full screen; the drawer stays mounted under it, so Back reveals it where it was.
  const [closing, setClosing] = useState(false);
  const dismiss = () => {
    if (closing) return;
    haptic('light');
    setClosing(true);
  };

  return (
    <div ref={root} className="fixed inset-0 z-30">
      <motion.button
        type="button"
        aria-label="Close settings"
        onClick={dismiss}
        className="absolute inset-0 cursor-default bg-scrim"
        initial={{ opacity: 0 }}
        animate={{ opacity: closing ? 0 : 1 }}
        transition={{ duration: 0.22 }}
      />
      <motion.aside
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
        className="glass-sheet absolute inset-y-0 right-0 w-[min(88vw,420px)] rounded-l-sheet border-r-0 shadow-sheet"
        initial={{ x: '100%' }}
        animate={{ x: closing ? '100%' : 0 }}
        transition={{ duration: 0.32, ease: [0.2, 0.8, 0.2, 1] }}
        onAnimationComplete={() => {
          if (closing) onClose();
        }}
        drag="x"
        dragDirectionLock
        dragConstraints={{ left: 0, right: 0 }}
        dragElastic={{ left: 0, right: 0.6 }}
        onDragEnd={(_, info) => {
          if (info.offset.x > 80 || info.velocity.x > 500) dismiss();
        }}
      >
        <div
          data-sheet-scroll
          className="h-full touch-pan-y overflow-y-auto overflow-x-hidden overscroll-contain px-6"
          style={{
            scrollbarWidth: 'none',
            paddingTop: 'calc(env(safe-area-inset-top) + 16px)',
            paddingBottom: 'calc(env(safe-area-inset-bottom) + 32px)',
          }}
        >
          <SheetHeader
            onClose={dismiss}
            onUpgrade={flags.skjaldCloud && (plan?.plan ?? 'free') === 'free' ? () => onOpen('cloud') : null}
          />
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
      </motion.aside>

      <AnimatePresence>
        {page !== null && shownPage !== null && (
          <motion.div
            key="page"
            ref={pageScroll}
            className="absolute inset-0 z-[60] overflow-y-auto overflow-x-hidden overscroll-contain bg-page"
            initial={{ transform: 'translateX(100%)' }}
            animate={{ transform: 'translateX(0%)' }}
            exit={{ transform: 'translateX(100%)' }}
            transition={{ duration: 0.26, ease: [0.32, 0.72, 0, 1] }}
            style={{ willChange: 'transform' }}
          >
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
                <h1 className="min-w-0 flex-1 truncate text-[1.25rem] font-bold tracking-[-0.025em] text-fg">
                  {settingsTitle(shownPage)}
                </h1>
              </div>
            </header>
            <div key={shownPage} className="animate-fade px-7 pb-[60px] pt-3">
              <SettingsPageView page={shownPage} />
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
