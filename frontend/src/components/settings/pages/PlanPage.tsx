'use client';

import { useState } from 'react';
import { ConfirmDialog } from '../ConfirmDialog';
import { PlanPreviewLabel } from '../plan/PlanPreviewLabel';
import { usePaywall, usePlan } from '../plan/PlanProvider';
import { ButtonRow, SettingsCard, SettingsRow, SwitchRow, ValueRow, MeterRow } from '../rows';
import { SETTINGS_FLAGS, settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';
import {
  CLOUD_NOT_AVAILABLE_NOTE,
  cancelAction,
  capCopy,
  cloudOfferLine,
  planCards,
  renewalLine,
  restoreNotice,
  wordsMeterCopy,
  type PlanCardId,
} from '../plan';

/**
 * Settings > Plan. Everything is free on the device: unlimited recording,
 * transcription, outcomes, Ask and export, no account. Nothing here ever gates
 * a local feature.
 *
 * Design rows (prototype `plan`):
 * - Free: "Your plan" card with one ValueRow, Free / "Current plan".
 * - Skjald Cloud, behind `ENABLE_SKJALD_CLOUD` (a preview against a local
 *   stand-in: Skjald Cloud has no backend):
 *   - Free also shows "Skjald Cloud · optional" ("For when one device is not
 *     enough. Everything above stays free either way."): the two features, then
 *     "39 kr a month" with "Try Skjald Cloud", which opens the paywall.
 *   - On Cloud: "Your plan" (Skjald Cloud, "39 kr a month · renews 1 August",
 *     "Cancel plan"), "This month" (Words used MeterRow), "Use the cloud for"
 *     (Sync between devices, The larger model) and "At the limit" ("Stop at
 *     100 000 words", on by default).
 * - Through the App Store (iPhone and iPad; the price is the store's, never a
 *   hard-coded one): "Your plan" also has "Restore purchases" (App Review
 *   requires it), "Cancel plan" opens Apple's subscription management, and
 *   there is no meter and no "At the limit" card, because nothing measures
 *   words. One line says sync and the larger model are not available yet.
 */
export function PlanPage() {
  const { device } = useSettingsNav();
  const { plan, billing, price, cancelCloud, restorePurchases, setFeature, setCapAtLimit } = usePlan();
  const paywall = usePaywall();
  const [cancelling, setCancelling] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<string | null>(null);
  const deviceName = settingsDeviceName(device);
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
      case 'cloud-offer': {
        const offer = cloudOfferLine(price);
        return (
          <SettingsCard
            key={id}
            title="Skjald Cloud · optional"
            description="For when one device is not enough. Everything above stays free either way."
          >
            <SettingsRow
              title="Sync between iPhone, iPad and Mac"
              description="Transcripts and outcomes, encrypted and stored in the EU. Audio stays on the device."
            />
            <SettingsRow title="A larger model for hard audio" description="Better with crosstalk, accents and noisy rooms." />
            {appStore && <SettingsRow description={CLOUD_NOT_AVAILABLE_NOTE} />}
            <ButtonRow
              title={offer.title}
              description={offer.description}
              actionLabel="Try Skjald Cloud"
              onAction={() => paywall.open('plan')}
            />
          </SettingsCard>
        );
      }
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
