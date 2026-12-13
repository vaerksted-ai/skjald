'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { hasCloudPlan, isEnterprise, trialLine } from '@/lib/cloudState';
import { upgradeOffers, type TierOffer } from '@/lib/cloudTiers';
import { useCloudStatus } from '@/services/cloudService';
import { ConfirmDialog } from '../ConfirmDialog';
import { CloudDevPanel } from './CloudDevPanel';
import { CloudAccountRow, CloudDeleteRow, CloudUsageMeter } from './CloudUsageRows';
import { ProcessOnChoice } from './ProcessOnChoice';
import { PlanPreviewLabel } from '../plan/PlanPreviewLabel';
import { usePlan } from '../plan/PlanProvider';
import { ButtonRow, SettingsCard, SettingsNote } from '../rows';
import { SETTINGS_FLAGS, settingsDeviceName, settingsFeature } from '../model';
import { useSettingsNav } from '../nav';
import {
  CLOUD_BENEFITS,
  CLOUD_PAGE_COPY,
  MAC_CLOUD_COPY,
  cancelAction,
  formatWords,
  purchaseNotice,
  renewalLine,
  restoreNotice,
} from '../plan';

/**
 * Settings > Skjald Cloud. Top to bottom:
 * - Signed out: sign in, then what Cloud is and the plans (choosing one asks you to sign in first).
 * - Signed in: who you are, your plan and Sign out; Process on (Device / Cloud); then, on a plan, the words used
 *   this month, an upgrade to a bigger plan and Manage plan, or, without one, what Cloud is and the plans.
 * - Enterprise (a whole email domain, billed by the organisation) has no plan to buy, upgrade or cancel here.
 * Last: Restore purchases (App Review requires it) and deleting the cloud account. Free keeps everything on the
 * device, and nothing here gates a local feature. Usage is in words, which is what the service counts.
 */
export function CloudPage() {
  const { device, open } = useSettingsNav();
  const { plan, billing, price, offers, startCloud, cancelCloud, restorePurchases } = usePlan();
  const cloud = useCloudStatus(SETTINGS_FLAGS.skjaldCloud);
  const [cancelling, setCancelling] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<string | null>(null);
  const [buying, setBuying] = useState<string | null>(null);
  const deviceName = settingsDeviceName(device);
  const appStore = billing === 'app-store';
  // A plan bought through a store or by card is managed on that store's or Stripe's page; only the stand-in cancels locally.
  const managedElsewhere = appStore || billing === 'card';

  if (!SETTINGS_FLAGS.skjaldCloud) return null;
  if (cloud.status === null) return <CloudDevPanel cloud={cloud} />;

  const signedIn = cloud.status.signedIn;

  // Mac: no plans, usage, paywall or account rows. Only where meetings are processed (Device is the default).
  if (!settingsFeature('plans', device)) {
    return (
      <>
        {signedIn ? <ProcessOnChoice /> : <SettingsNote>{MAC_CLOUD_COPY.signedOut}</SettingsNote>}
        <CloudDevPanel cloud={cloud} />
        {signedIn && <SettingsNote>{MAC_CLOUD_COPY.cloudNote}</SettingsNote>}
      </>
    );
  }
  const enterprise = isEnterprise(cloud.status);
  const onPlan = hasCloudPlan(cloud.status) || plan?.plan === 'cloud';
  const cancel = plan?.plan === 'cloud' && billing ? cancelAction(billing, plan.autoRenews) : null;
  const upgrades = upgradeOffers(offers, cloud.status.tier?.id);

  const restore = async () => {
    if (!restorePurchases) return;
    setRestoring(true);
    setRestoreResult(null);
    setRestoreResult(restoreNotice(await restorePurchases(), deviceName));
    setRestoring(false);
  };

  const choose = async (offer: TierOffer) => {
    if (!signedIn) {
      toast(purchaseNotice('sign_in_required', billing ?? 'app-store'));
      return;
    }
    // A card plan is changed on Stripe's page; the App Store changes it when the bigger product is bought.
    if (onPlan && billing === 'card') {
      void cancelCloud();
      return;
    }
    setBuying(offer.tier);
    const result = await startCloud(offer.tier);
    setBuying(null);
    const notice = purchaseNotice(result, billing ?? 'app-store');
    if (notice) toast(notice);
  };

  const tierRows = (list: readonly TierOffer[], action: string) =>
    list.map((offer) => (
      <ButtonRow
        key={offer.tier}
        title={offer.name}
        description={`${formatWords(offer.words)} words a month${offer.displayPrice ? ` · ${offer.displayPrice} a month` : ''}`}
        actionLabel={buying === offer.tier ? 'Working…' : action}
        disabled={buying !== null}
        onAction={() => void choose(offer)}
      />
    ));

  const benefits = (
    <ul className="mb-6 divide-y divide-rule border-y border-rule">
      {CLOUD_BENEFITS.map((point) => (
        <li key={point} className="flex items-baseline gap-3 py-[13px] text-[0.9375rem] leading-[1.45] text-fg">
          <span aria-hidden className="relative -top-0.5 h-1.5 w-1.5 shrink-0 rounded-full bg-cyan" />
          <span>{point}</span>
        </li>
      ))}
    </ul>
  );

  const plans = (
    <SettingsCard
      title="Plans"
      description={trialLine(cloud.status.trialWordsLeft) ?? undefined}
    >
      {offers.length > 0 ? (
        tierRows(offers, signedIn ? 'Choose' : 'Sign in to choose')
      ) : (
        <SettingsNote>
          {billing === 'local' ? 'Plans are not connected in this build.' : 'Plans are not available right now. Try again in a moment.'}
        </SettingsNote>
      )}
    </SettingsCard>
  );

  const restoreRow = restorePurchases && (
    <ButtonRow
      title="Restore purchases"
      description={restoreResult ?? 'Subscribed with this Apple ID on another device? Get Skjald Cloud back here.'}
      actionLabel={restoring ? 'Restoring…' : 'Restore'}
      disabled={restoring}
      onAction={() => void restore()}
    />
  );

  return (
    <>
      {billing === 'local' && <PlanPreviewLabel className="mb-3" />}

      {!signedIn ? (
        <>
          <SettingsCard title="Sign in to use Cloud" description={CLOUD_PAGE_COPY.signedOut}>
            <ButtonRow
              title="Sign in or create account"
              description="Email code or Apple. New here? The first sign-in creates your account."
              actionLabel="Continue"
              onAction={() => open('account')}
            />
          </SettingsCard>
          {benefits}
        </>
      ) : (
        <>
          <SettingsCard>
            <CloudAccountRow cloud={cloud} />
          </SettingsCard>

          <ProcessOnChoice />

          {onPlan ? (
            <>
              <SettingsCard>
                <CloudUsageMeter cloud={cloud} />
              </SettingsCard>
              {!enterprise && upgrades.length > 0 && <SettingsCard title="Upgrade">{tierRows(upgrades, 'Upgrade')}</SettingsCard>}
              {!enterprise && (
                <SettingsCard>
                  <ButtonRow
                    title="Manage plan"
                    description={
                      plan?.plan === 'cloud' ? (
                        <>
                          {renewalLine(plan.renewsOn, plan.autoRenews, price)}
                          {cancel?.note && <span className="mt-1 block">{cancel.note}</span>}
                        </>
                      ) : (
                        'Change or cancel your plan.'
                      )
                    }
                    actionLabel={cancel?.label ?? 'Cancel plan'}
                    disabled={plan === null}
                    onAction={() => (managedElsewhere ? void cancelCloud() : setCancelling(true))}
                  />
                </SettingsCard>
              )}
            </>
          ) : (
            <>
              {benefits}
              {plans}
            </>
          )}

          <SettingsCard>
            {restoreRow}
            <CloudDeleteRow cloud={cloud} />
          </SettingsCard>
        </>
      )}

      <CloudDevPanel cloud={cloud} />

      <SettingsNote>{CLOUD_PAGE_COPY.cloudNote}</SettingsNote>

      {!managedElsewhere && (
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
