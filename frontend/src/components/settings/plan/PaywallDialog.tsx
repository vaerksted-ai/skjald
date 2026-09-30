'use client';

import { useState } from 'react';
import { Dialog } from 'radix-ui';
import { invoke } from '@tauri-apps/api/core';
import { Check } from 'lucide-react';
import type { BillingKind } from '@/services/planService';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import { settingsDeviceName } from '../model';
import { useSettingsDevice } from '../nav';
import {
  CLOUD_NOT_AVAILABLE_NOTE,
  PAYWALL_CLOUD_ROWS,
  PAYWALL_FREE_ROWS,
  PAYWALL_LEGAL_LINKS,
  formatKr,
  paywallEyebrow,
  paywallFootnote,
  pricePerMonth,
  purchaseNotice,
  subscriptionDisclosure,
  type PaywallSource,
  type StartResult,
} from '../plan';
import { PlanPreviewLabel } from './PlanPreviewLabel';

function Rows({ rows }: { rows: readonly string[] }) {
  return (
    <ul className="mt-3.5 flex flex-col gap-2">
      {rows.map((row) => (
        <li key={row} className="flex gap-[9px] text-[14px] leading-[1.45] text-ink">
          <Check aria-hidden className="mt-[3px] h-3.5 w-3.5 shrink-0 text-accent" strokeWidth={2.4} />
          <span>{row}</span>
        </li>
      ))}
    </ul>
  );
}

/**
 * The Skjald Cloud paywall (design handoff v4, "Plan: Skjald Cloud"): Free and
 * Cloud side by side, then "Not now" and "Start Skjald Cloud". A centred card on
 * every device (the phone's is 24 px short of the screen's width). It only offers:
 * dismissing it, or never opening it, changes nothing on the device.
 *
 * Through the App Store (`billing`) the price is the store's own string, the
 * button waits for it, and Apple's subscription disclosure and the Terms of
 * Use and Privacy Policy links sit above the buttons. The disclosure and the
 * links are LEGAL COPY PENDING SIGN-OFF (see plan.ts).
 */
export function PaywallDialog({
  open,
  onOpenChange,
  source,
  billing,
  price,
  onStart,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  source: PaywallSource;
  billing: BillingKind;
  /** The price to quote; null while the store has not said (the button waits). */
  price: string | null;
  /** Resolves to how the attempt ended; the paywall closes only on `started`. */
  onStart: () => Promise<StartResult>;
}) {
  const deviceName = settingsDeviceName(useSettingsDevice());
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const appStore = billing === 'app-store';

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
    if (result === 'started') changeOpen(false);
    else setNotice(purchaseNotice(result));
  };

  return (
    <Dialog.Root open={open} onOpenChange={changeOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[70] animate-fade bg-scrim" />
        <Dialog.Content
          className={`fixed left-1/2 top-1/2 z-[71] max-h-[calc(100%-24px)] w-[calc(100%-24px)] max-w-[540px] -translate-x-1/2 -translate-y-1/2 animate-rise overflow-y-auto rounded-[22px] border-[0.5px] border-ink/[0.16] bg-paper/[0.97] p-7 shadow-[0_24px_60px_rgba(14,13,28,0.22),inset_0_1px_0_rgba(255,255,255,0.9)] backdrop-blur-[30px] backdrop-saturate-[1.8] focus-visible:outline-none ${deskReducedTransparency}`}
        >
          <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
            <div className="font-mono text-eyebrow uppercase text-accent">{paywallEyebrow(source)}</div>
            <PlanPreviewLabel />
          </div>
          <Dialog.Title className="mt-2.5 text-[28px] font-bold leading-[1.1] tracking-[-0.032em] text-ink">
            Skjald Cloud
          </Dialog.Title>
          <Dialog.Description className="mt-2 text-pretty font-serif text-[17px] leading-[1.5] text-ink-secondary">
            One plan, one price. Add it when one device is not enough.
          </Dialog.Description>

          <div className="mt-5 grid grid-cols-2 gap-2.5">
            <section aria-labelledby="paywall-free" className="rounded-[15px] border border-hairline p-4">
              <div className="flex items-baseline justify-between">
                <h3 id="paywall-free" className="text-[15px] font-bold text-ink">
                  Free
                </h3>
                <span className="font-mono text-[12px] uppercase tracking-[0.08em] text-ink-muted">Current</span>
              </div>
              <div className="mt-0.5 text-[13px] text-ink-secondary">{formatKr(0)}</div>
              <Rows rows={PAYWALL_FREE_ROWS} />
            </section>
            <section aria-labelledby="paywall-cloud" className="rounded-[15px] border-[1.5px] border-ink bg-lift p-4">
              <h3 id="paywall-cloud" className="text-[15px] font-bold text-ink">
                Cloud
              </h3>
              <div className="mt-0.5 text-[13px] text-ink-secondary">{pricePerMonth(price)}</div>
              <Rows rows={PAYWALL_CLOUD_ROWS} />
            </section>
          </div>

          {appStore && (
            <div className="mt-4 flex flex-col gap-2 text-pretty text-[12px] leading-[1.5] text-ink-muted">
              <p>{CLOUD_NOT_AVAILABLE_NOTE}</p>
              {subscriptionDisclosure(price).map((line) => (
                <p key={line}>{line}</p>
              ))}
              <p className="flex gap-x-4">
                {PAYWALL_LEGAL_LINKS.map(({ label, url }) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() =>
                      invoke('open_external_url', { url }).catch((error) =>
                        console.error(`Failed to open ${label}:`, error),
                      )
                    }
                    className="min-h-11 text-[12.5px] font-semibold text-ink underline underline-offset-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {label}
                  </button>
                ))}
              </p>
            </div>
          )}
          {notice && (
            <p role="status" className="mt-3 text-pretty text-[13px] leading-[1.5] text-ink">
              {notice}
            </p>
          )}

          <div className="mt-[22px] flex flex-wrap items-center gap-x-2.5 gap-y-3.5">
            <p className="min-w-0 flex-1 basis-[220px] text-pretty text-[12.5px] leading-[1.5] text-ink-muted">
              {paywallFootnote(deviceName)}
            </p>
            <button
              type="button"
              onClick={() => changeOpen(false)}
              disabled={busy}
              className="press min-h-11 shrink-0 rounded-[12px] border-[1.5px] border-hairline px-4 text-[14px] font-semibold text-ink transition-colors hover:border-ink-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:opacity-50"
            >
              Not now
            </button>
            <button
              type="button"
              onClick={() => void start()}
              disabled={busy || (appStore && price === null)}
              className="press min-h-11 shrink-0 rounded-[12px] bg-ink px-[18px] text-[14px] font-semibold text-paper transition-colors hover:bg-ink-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:opacity-50"
            >
              {busy ? 'Working…' : 'Start Skjald Cloud'}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
