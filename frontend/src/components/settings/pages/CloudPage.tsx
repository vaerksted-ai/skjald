'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { tierWordsLine } from '@/lib/cloudState';
import { useCloudStatus } from '@/services/cloudService';
import { ConfirmDialog } from '../ConfirmDialog';
import { CloudDevPanel } from './CloudDevPanel';
import { CloudUsageRows } from './CloudUsageRows';
import { PlanPreviewLabel } from '../plan/PlanPreviewLabel';
import { usePaywall, usePlan } from '../plan/PlanProvider';
import { ButtonRow, MeterRow, SettingsCard, SettingsNote, SwitchRow, ValueRow } from '../rows';
import { SETTINGS_FLAGS, settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';
import { useSettingsSummary } from '../useSettingsSummary';
import {
  CLOUD_NOT_AVAILABLE_NOTE,
  CLOUD_PAGE_COPY,
  CLOUD_POINTS,
  cancelAction,
  renewalLine,
  restoreNotice,
  wordsMeterCopy,
} from '../plan';

/**
 * Settings > Skjald Cloud (prototype `Skjald Cloud` section), behind `ENABLE_SKJALD_CLOUD`.
 * Rows, top to bottom: the plan (Start opens the plan card; on Cloud, Cancel plan or, through the
 * App Store, Manage in iOS Settings), Process on, "Larger model for hard audio", "Sync outcomes
 * and transcripts", the words bar, and the cloud note. A cloud switch on Free opens the plan
 * card instead of moving. Free keeps everything on the device, and nothing here gates a local
 * feature. There is NO backend: sync, the larger model and word metering do not exist, so the
 * page says so where it sells them (`CLOUD_NOT_AVAILABLE_NOTE`) and the flag stays off until
 * they do. "Restore purchases" stays (App Review requires it). Past the included words
 * processing goes back to the device and nothing extra is billed, so there is no cap switch.
 */
export function CloudPage() {
  const { device, open } = useSettingsNav();
  const summary = useSettingsSummary('cloud');
  const { plan, billing, price, cancelCloud, restorePurchases, setFeature } = usePlan();
  const paywall = usePaywall();
  const cloud = useCloudStatus(SETTINGS_FLAGS.skjaldCloud);
  const [cancelling, setCancelling] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<string | null>(null);
  const deviceName = settingsDeviceName(device);
  const appStore = billing === 'app-store';
  // A plan bought through a store or by card is managed on that store's or Stripe's page; only the stand-in cancels locally.
  const managedElsewhere = appStore || billing === 'card';
  const onCloud = plan?.plan === 'cloud';

  const restore = async () => {
    if (!restorePurchases) return;
    setRestoring(true);
    setRestoreResult(null);
    setRestoreResult(restoreNotice(await restorePurchases(), deviceName));
    setRestoring(false);
  };

  if (!SETTINGS_FLAGS.skjaldCloud) return null;

  const cancel = plan?.plan === 'cloud' && billing ? cancelAction(billing, plan.autoRenews) : null;
  const meter =
    plan?.plan === 'cloud'
      ? wordsMeterCopy(plan.wordsUsedThisCycle ?? 0, plan.capAtLimit, plan.renewsOn, deviceName)
      : null;

  // The words of the tier the service names, where it does; the placeholder copy otherwise.
  const tierWords = tierWordsLine(cloud.status?.tier);
  const points = tierWords ? CLOUD_POINTS.map((p) => (/words a month/.test(p) ? tierWords : p)) : CLOUD_POINTS;

  return (
    <>
      <PlanPreviewLabel className="mb-3" />
      <SettingsCard>
        <ButtonRow
          title={CLOUD_PAGE_COPY.planTitle}
          description={
            plan?.plan === 'cloud' ? (
              <>
                {renewalLine(plan.renewsOn, plan.autoRenews, price)}
                {cancel?.note && <span className="mt-1 block">{cancel.note}</span>}
              </>
            ) : (
              CLOUD_PAGE_COPY.planOff
            )
          }
          actionLabel={onCloud ? (cancel?.label ?? 'Cancel plan') : 'Start'}
          disabled={plan === null}
          onAction={() => {
            if (onCloud) return managedElsewhere ? void cancelCloud() : setCancelling(true);
            // A purchase is tied to the account: sign in first (the rows are below).
            if (managedElsewhere && cloud.status && !cloud.status.signedIn) {
              toast('Sign in first', { description: 'The plan belongs to your Skjald account. Sign in below, then start it.' });
              return;
            }
            paywall.open('plan');
          }}
        />
        <ValueRow title="Process on" value={summary.processOn} onPress={() => open('processOn')} />
        <SwitchRow
          title={CLOUD_PAGE_COPY.modelTitle}
          description={CLOUD_PAGE_COPY.modelNote}
          checked={plan?.plan === 'cloud' && plan.features.model}
          onCheckedChange={(on) => (plan?.plan === 'cloud' ? void setFeature('model', on) : paywall.open('model'))}
        />
        <SwitchRow
          title={CLOUD_PAGE_COPY.syncTitle}
          description={CLOUD_PAGE_COPY.syncNote}
          checked={plan?.plan === 'cloud' && plan.features.sync}
          onCheckedChange={(on) => (plan?.plan === 'cloud' ? void setFeature('sync', on) : paywall.open('sync'))}
        />
        {meter && (
          <MeterRow
            title={CLOUD_PAGE_COPY.wordsTitle}
            nearLimitDescription={meter.nearLimitDescription}
            value={meter.value}
            fraction={meter.fraction}
          />
        )}
        <CloudUsageRows cloud={cloud} device={device} />
        {restorePurchases && (
          <ButtonRow
            title="Restore purchases"
            description={restoreResult ?? 'Subscribed with this Apple ID on another device? Get Skjald Cloud back here.'}
            actionLabel={restoring ? 'Restoring…' : 'Restore'}
            disabled={restoring}
            onAction={() => void restore()}
          />
        )}
      </SettingsCard>

      <CloudDevPanel cloud={cloud} />

      {!onCloud && plan !== null && (
        <ul className="mb-6 divide-y divide-rule border-y border-rule">
          {points.map((point) => (
            <li key={point} className="flex items-baseline gap-3 py-[13px] text-[15px] leading-[1.45] text-fg">
              <span aria-hidden className="relative -top-0.5 h-1.5 w-1.5 shrink-0 rounded-full bg-cyan" />
              <span>{point}</span>
            </li>
          ))}
        </ul>
      )}
      {appStore && <SettingsNote className="mb-3 text-pink">{CLOUD_NOT_AVAILABLE_NOTE}</SettingsNote>}
      <SettingsNote>{CLOUD_PAGE_COPY.cloudNote}</SettingsNote>

      {!appStore && (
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
