'use client';

import { useState } from 'react';
import { deviceWordNow } from '@/hooks/usePlatform';
import { ConfirmDialog } from '../ConfirmDialog';
import { PlanPreviewLabel } from '../plan/PlanPreviewLabel';
import { usePaywall, usePlan } from '../plan/PlanProvider';
import { ButtonRow, SettingsCard, SettingsRow, SwitchRow, ValueRow, MeterRow } from '../rows';
import { SETTINGS_FLAGS, settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';
import { useSettingsSummary } from '../useSettingsSummary';
import {
  CLOUD_NOT_AVAILABLE_NOTE,
  cancelAction,
  capCopy,
  CLOUD_CANCEL_NOTE,
  CLOUD_POINTS,
  cloudFreeNote,
  planCards,
  renewalLine,
  restoreNotice,
  wordsMeterCopy,
  type PlanCardId,
} from '../plan';

/**
 * Settings > Skjald Cloud (prototype `cloud`), behind `ENABLE_SKJALD_CLOUD`. Everything is free
 * on the device: unlimited recording, transcription, outcomes, Ask and export, no account.
 * Nothing here ever gates a local feature. There is NO backend: sync, the larger model and
 * word metering do not exist, so the page says so wherever it sells them
 * (`CLOUD_NOT_AVAILABLE_NOTE`) and the flag stays off until they do.
 *
 * - Not on Cloud: the offer, as the prototype has it. One price, four points, what stays free,
 *   "Start Skjald Cloud" (opens the paywall) and "Cancel any time."
 * - On Cloud: "Your plan" ("39 kr a month · renews 1 August", Cancel plan), then, where words
 *   are measured, "This month" (Words used), "Use the cloud for" and "At the limit".
 * - Through the App Store (iPhone and iPad; the price is the store's, never a hard-coded one):
 *   "Restore purchases" (App Review requires it), "Cancel plan" opens Apple's subscription
 *   management, and there is no meter, because nothing measures words.
 */
export function CloudPage() {
  const { device, open } = useSettingsNav();
  const summary = useSettingsSummary('cloud');
  const { plan, billing, price, cancelCloud, restorePurchases, setFeature, setCapAtLimit } = usePlan();
  const paywall = usePaywall();
  const [cancelling, setCancelling] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<string | null>(null);
  const deviceName = settingsDeviceName(device);
  const deviceWord = deviceWordNow();
  const cards = planCards(SETTINGS_FLAGS, plan);
  const appStore = billing === 'app-store';

  const restore = async () => {
    if (!restorePurchases) return;
    setRestoring(true);
    setRestoreResult(null);
    setRestoreResult(restoreNotice(await restorePurchases(), deviceName));
    setRestoring(false);
  };

  const restoreRow = restorePurchases && (
    <ButtonRow
      key="restore"
      title="Restore purchases"
      description={restoreResult ?? 'Subscribed with this Apple ID on another device? Get Skjald Cloud back here.'}
      actionLabel={restoring ? 'Restoring…' : 'Restore'}
      disabled={restoring}
      onAction={() => void restore()}
    />
  );

  const card = (id: PlanCardId) => {
    switch (id) {
      case 'your-plan':
        if (plan?.plan === 'cloud' && billing) {
          const cancel = cancelAction(billing, plan.autoRenews);
          return (
            <SettingsCard key={id} title="Your plan">
              <ButtonRow
                title="Skjald Cloud"
                description={
                  <>
                    {renewalLine(plan.renewsOn, plan.autoRenews, price)}
                    {cancel.note && <span className="mt-1 block">{cancel.note}</span>}
                  </>
                }
                actionLabel={cancel.label}
                onAction={() => (appStore ? void cancelCloud() : setCancelling(true))}
              />
              {restoreRow}
            </SettingsCard>
          );
        }
        return (
          <SettingsCard key={id} title="Your plan">
            <ValueRow
              title="Free"
              description={`Recording, transcription and outcomes on this ${deviceName}. Unlimited, no account.`}
              value="Current plan"
            />
            {restoreRow}
          </SettingsCard>
        );
      case 'cloud-offer':
        return (
          <div key={id}>
            <p className="font-sans text-[30px] font-bold leading-[1.05] tracking-[-0.035em] text-fg [text-wrap:pretty]">
              One plan. Add it when one device is not enough.
            </p>
            <div className="mt-[18px] flex items-baseline gap-2">
              {price ? (
                <>
                  <span className="bg-sunset bg-clip-text text-[44px] font-bold tracking-[-0.04em] text-transparent">{price}</span>
                  <span className="text-[15px] text-ink-muted">a month</span>
                </>
              ) : (
                <span className="text-[15px] text-ink-muted">Price not available</span>
              )}
            </div>
            <ul className="mt-[22px] divide-y divide-rule border-y border-rule">
              {CLOUD_POINTS.map((point) => (
                <li key={point} className="flex items-baseline gap-3 py-[13px] text-[15.5px] leading-[1.45] text-fg">
                  <span aria-hidden className="relative -top-0.5 h-1.5 w-1.5 shrink-0 rounded-full bg-cyan" />
                  <span>{point}</span>
                </li>
              ))}
            </ul>
            <p className="glass mt-[22px] !rounded-[16px] px-4 py-3.5 text-[13.5px] leading-[1.5] text-ink-muted [text-wrap:pretty]">
              {cloudFreeNote(deviceWord)}
            </p>
            {appStore && <p className="mt-3 text-[13px] leading-[1.5] text-pink">{CLOUD_NOT_AVAILABLE_NOTE}</p>}
            <button
              type="button"
              onClick={() => paywall.open('plan')}
              className="press mt-[22px] h-14 w-full rounded-full bg-sunset text-[16px] font-semibold text-on-sunset shadow-button-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
            >
              Start Skjald Cloud
            </button>
            <p className="mt-3 text-center text-[13px] leading-[1.5] text-dim">{CLOUD_CANCEL_NOTE}</p>
          </div>
        );
      case 'this-month': {
        if (plan?.plan !== 'cloud') return null;
        if (plan.wordsUsedThisCycle === null) return null;
        const meter = wordsMeterCopy(plan.wordsUsedThisCycle, plan.capAtLimit, plan.renewsOn, deviceName);
        return (
          <SettingsCard key={id} title="This month">
            <MeterRow
              title="Words used"
              description={meter.description}
              nearLimitDescription={meter.nearLimitDescription}
              value={meter.value}
              fraction={meter.fraction}
            />
          </SettingsCard>
        );
      }
      case 'use-the-cloud':
        if (plan?.plan !== 'cloud') return null;
        return (
          <SettingsCard key={id} title="Use the cloud for">
            <SwitchRow
              title="Sync between devices"
              description="Transcripts and outcomes on your iPhone, iPad and Mac."
              checked={plan.features.sync}
              onCheckedChange={(on) => void setFeature('sync', on)}
            />
            <SwitchRow
              title="The larger model"
              description={`Off means transcription stays on this ${deviceName} and costs nothing.`}
              checked={plan.features.model}
              onCheckedChange={(on) => void setFeature('model', on)}
            />
            {appStore && <SettingsRow description={CLOUD_NOT_AVAILABLE_NOTE} />}
          </SettingsCard>
        );
      case 'at-the-limit': {
        if (plan?.plan !== 'cloud') return null;
        const cap = capCopy(plan.capAtLimit, plan.renewsOn, deviceName);
        return (
          <SettingsCard key={id} title="At the limit">
            <SwitchRow
              title={cap.title}
              description={cap.description}
              checked={plan.capAtLimit}
              onCheckedChange={(on) => void setCapAtLimit(on)}
            />
          </SettingsCard>
        );
      }
    }
  };

  return (
    <>
      {SETTINGS_FLAGS.skjaldCloud && <PlanPreviewLabel className="mb-3" />}
      {SETTINGS_FLAGS.skjaldCloud && (
        <SettingsCard>
          <ValueRow title="Process on" value={summary.processOn} onPress={() => open('processOn')} />
        </SettingsCard>
      )}
      {cards.map(card)}
      {SETTINGS_FLAGS.skjaldCloud && !appStore && (
        <ConfirmDialog
          open={cancelling}
          onOpenChange={setCancelling}
          title="Cancel Skjald Cloud?"
          body={`You are back on Free. Nothing on this ${deviceName} is lost, and everything on it keeps working.`}
          confirmLabel="Cancel plan"
          onConfirm={() => void cancelCloud()}
        />
      )}
    </>
  );
}
