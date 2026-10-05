'use client';

import { useState } from 'react';
import { Dialog } from 'radix-ui';
import { invoke } from '@tauri-apps/api/core';
import type { BillingKind, PlanKind, PlanState } from '@/services/planService';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import { settingsDeviceName } from '../model';
import { useSettingsDevice } from '../nav';
import {
  CLOUD_NOT_AVAILABLE_NOTE,
  CLOUD_WORDS_INCLUDED,
  PAYWALL_LEGAL_LINKS,
  PLAN_ACTIVE_NOTE,
  PLAN_BILLING_NOTE,
  PLAN_CARD_EYEBROW,
  PLAN_CARD_POINTS,
  PLAN_CONFIRMING,
  PLAN_TEAM_LABEL,
  PLAN_TEAM_URL,
  activeHeadline,
  cardPrice,
  formatWords,
  purchaseNotice,
  restoreNotice,
  subscribeLabel,
  cardDisclosure,
  subscriptionDisclosure,
  type PaywallSource,
  type StartResult,
} from '../plan';
import { PlanPreviewLabel } from './PlanPreviewLabel';

function openExternal(url: string, label: string) {
  invoke('open_external_url', { url }).catch((error) => console.error(`Failed to open ${label}:`, error));
}

const LINK = 'min-h-11 text-[13px] text-cyan focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * The plan and purchase card (design v5.1 "Plan and purchase"): one card with three states.
 * Offer (price, the points, Subscribe, how Apple bills it, Restore purchases, Team and
 * Enterprise), confirming with the App Store, and active (renews date, words, Manage in iOS
 * Settings, Restore purchases). Start in Settings and the cloud-without-plan prompt both open
 * it. The plan turns on only when the purchase completes: `plan` is what the service says,
 * never what this card hopes.
 *
 * Through the App Store the price is the store's own string and Subscribe waits for it; the
 * "39 kr" shown meanwhile is the prototype's fallback and is never charged. Apple's
 * subscription disclosure and the Terms / Privacy links stay under the card's copy
 * (LEGAL COPY PENDING SIGN-OFF, see plan.ts).
 */
export function PaywallDialog({
  open,
  onOpenChange,
  billing,
  price,
  plan,
  onStart,
  onManage,
  onRestore,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  source: PaywallSource;
  billing: BillingKind;
  /** The store's price; null while it has not said (Subscribe waits, the card shows the fallback). */
  price: string | null;
  plan: PlanState | null;
  /** Resolves to how the attempt ended. */
  onStart: () => Promise<StartResult>;
  /** Apple's subscription management through the App Store; cancels locally in the stand-in. */
  onManage: () => Promise<boolean>;
  onRestore: (() => Promise<PlanKind | 'failed' | 'account_conflict'>) | null;
}) {
  const deviceName = settingsDeviceName(useSettingsDevice());
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const appStore = billing === 'app-store';
  const card = billing === 'card';
  const active = plan?.plan === 'cloud';

  const changeOpen = (next: boolean) => {
    // The payment sheet is up: leaving now would strand the result.
    if (!next && busy) return;
    if (!next) setNotice(null);
    onOpenChange(next);
  };

  const start = async () => {
    setBusy(true);
    setNotice(null);
    const result = await onStart();
    setBusy(false);
    setNotice(purchaseNotice(result, billing));
  };

  const restore = async () => {
    if (!onRestore) return;
    setBusy(true);
    setNotice(null);
    setNotice(restoreNotice(await onRestore(), deviceName));
    setBusy(false);
  };

  const words = plan?.plan === 'cloud' ? (plan.wordsUsedThisCycle ?? 0) : 0;

  return (
    <Dialog.Root open={open} onOpenChange={changeOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[70] animate-fade bg-scrim" />
        <Dialog.Content
          className={`glass-sheet fixed left-1/2 top-1/2 z-[71] max-h-[calc(100%-24px)] w-[calc(100%-24px)] max-w-[400px] -translate-x-1/2 -translate-y-1/2 animate-rise overflow-y-auto !rounded-[28px] p-7 focus-visible:outline-none ${deskReducedTransparency}`}
        >
          <Dialog.Description className="sr-only">
            The Skjald Cloud plan: what it costs, what it includes and how it is billed.
          </Dialog.Description>
          <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
            <Dialog.Title className="font-mono text-eyebrow uppercase text-dim">
              {active ? `${PLAN_CARD_EYEBROW} · Active` : PLAN_CARD_EYEBROW}
            </Dialog.Title>
            <PlanPreviewLabel />
          </div>

          {busy && !active ? (
            <div role="status" className="flex flex-col items-center gap-4 py-[60px]">
              <span aria-hidden className="h-2.5 w-2.5 animate-pulse rounded-full bg-[#FF8A5B]" />
              <div className="font-serif text-[20px] italic text-fg">{PLAN_CONFIRMING}</div>
            </div>
          ) : active && plan ? (
            <div className="mt-4 flex flex-col gap-4">
              <div className="text-[24px] font-bold leading-[1.15] tracking-[-0.02em] text-fg">
                {activeHeadline(plan.renewsOn, plan.autoRenews, price)}
              </div>
              <div>
                <div className="flex items-baseline justify-between text-[14.5px] font-semibold text-fg">
                  <span>Words this month</span>
                  <span className="font-mono text-[12.5px] font-normal text-ink-muted">
                    {formatWords(words)} of {formatWords(CLOUD_WORDS_INCLUDED)}
                  </span>
                </div>
                <div className="mt-2.5 h-1.5 overflow-hidden rounded-full bg-hairline">
                  <div
                    className="h-full rounded-full bg-sunset"
                    style={{ width: `${Math.min(100, (words / CLOUD_WORDS_INCLUDED) * 100)}%` }}
                  />
                </div>
              </div>
              <p className="text-[13.5px] leading-[1.5] text-ink-muted">{PLAN_ACTIVE_NOTE}</p>
              {appStore && <p className="text-[13px] leading-[1.5] text-pink">{CLOUD_NOT_AVAILABLE_NOTE}</p>}
              <button
                type="button"
                onClick={() => void onManage()}
                className="press h-12 rounded-full border-[0.5px] border-rule text-[15px] font-semibold text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                {appStore ? 'Manage in iOS Settings' : card ? 'Manage billing' : 'Cancel plan'}
              </button>
              <div className="flex items-center justify-between">
                {onRestore ? (
                  <button type="button" onClick={() => void restore()} className={LINK}>
                    Restore purchases
                  </button>
                ) : (
                  <span />
                )}
                <button type="button" onClick={() => changeOpen(false)} className={`${LINK} !text-dim`}>
                  Close
                </button>
              </div>
            </div>
          ) : (
            <>
              <div className="mt-4 flex items-baseline gap-2">
                <span className="text-[44px] font-bold leading-none tracking-[-0.04em] text-fg">
                  {cardPrice(price)}
                </span>
                <span className="text-[14px] text-ink-muted">a month</span>
              </div>
              <ul className="mt-[22px] divide-y divide-rule border-t border-rule">
                {PLAN_CARD_POINTS.map((point) => (
                  <li key={point} className="py-3 text-[15px] leading-[1.4] text-fg">
                    {point}
                  </li>
                ))}
              </ul>
              {appStore && <p className="mt-2 text-[13px] leading-[1.5] text-pink">{CLOUD_NOT_AVAILABLE_NOTE}</p>}
              <button
                type="button"
                onClick={() => void start()}
                disabled={appStore && price === null}
                className="press mt-[22px] h-[54px] w-full rounded-full bg-sunset text-[16px] font-bold text-on-sunset shadow-button-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:opacity-50"
              >
                {subscribeLabel(price)}
              </button>
              <p className="mt-4 text-pretty text-[12.5px] leading-[1.5] text-ink-muted">{PLAN_BILLING_NOTE}</p>
              {(appStore || card) && (
                <div className="mt-2 flex flex-col gap-2 text-pretty text-[12px] leading-[1.5] text-dim">
                  {(card ? cardDisclosure(price) : subscriptionDisclosure(price === null ? null : price)).map((line) => (
                    <p key={line}>{line}</p>
                  ))}
                  <p className="flex gap-x-4">
                    {PAYWALL_LEGAL_LINKS.map(({ label, url }) => (
                      <button key={label} type="button" onClick={() => openExternal(url, label)} className={`${LINK} underline underline-offset-2`}>
                        {label}
                      </button>
                    ))}
                  </p>
                </div>
              )}
              <div className="mt-1 flex items-center justify-between">
                {onRestore ? (
                  <button type="button" onClick={() => void restore()} className={LINK}>
                    Restore purchases
                  </button>
                ) : (
                  <span />
                )}
                <button type="button" onClick={() => openExternal(PLAN_TEAM_URL, PLAN_TEAM_LABEL)} className={LINK}>
                  {PLAN_TEAM_LABEL}
                </button>
              </div>
              {notice && (
                <p role="status" className="mt-2 text-pretty text-[13px] leading-[1.5] text-fg">
                  {notice}
                </p>
              )}
              <button type="button" onClick={() => changeOpen(false)} className={`${LINK} mt-1 w-full !text-dim`}>
                Not now
              </button>
            </>
          )}
          {active && notice && (
            <p role="status" className="mt-2 text-pretty text-[13px] leading-[1.5] text-fg">
              {notice}
            </p>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
