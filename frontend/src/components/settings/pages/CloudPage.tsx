"use client";

import { useState } from "react";
import { isEnterprise, trialLine } from "@/lib/cloudState";
import { useCloudStatus } from "@/services/cloudService";
import { ConfirmDialog } from "../ConfirmDialog";
import { CloudDevPanel } from "./CloudDevPanel";
import { CloudSignInRows } from "./CloudSignInRows";
import { CloudUsageRows } from "./CloudUsageRows";
import { ProcessOnChoice } from "./ProcessOnChoice";
import { PlanPreviewLabel } from "../plan/PlanPreviewLabel";
import { usePaywall, usePlan } from "../plan/PlanProvider";
import { ButtonRow, SettingsCard, SettingsNote, ValueRow } from "../rows";
import { SETTINGS_FLAGS, settingsDeviceName } from "../model";
import { useSettingsNav } from "../nav";
import {
  CLOUD_PAGE_COPY,
  cancelAction,
  renewalLine,
  restoreNotice,
} from "../plan";

/**
 * Settings > Skjald Cloud, behind `ENABLE_SKJALD_CLOUD`. One page, top to bottom:
 * - Signed out: the sign-in rows and nothing else (the plan, the words and Process on belong to the account).
 * - Signed in: Process on (Device / Cloud), the plan (Start opens the plan card; on Cloud, Cancel plan
 *   or, through the App Store, Manage in iOS Settings), the account with its words, Restore purchases.
 * Free keeps everything on the device, and nothing here gates a local feature. "Restore purchases"
 * stays in both states (App Review requires it). Past the included words processing goes back to the
 * device and nothing extra is billed, so there is no cap switch. Sync and the larger model do not
 * exist, so the page does not offer them.
 */
export function CloudPage() {
  const { device } = useSettingsNav();
  const { plan, billing, price, cancelCloud, restorePurchases } = usePlan();
  const paywall = usePaywall();
  const cloud = useCloudStatus(SETTINGS_FLAGS.skjaldCloud);
  const [cancelling, setCancelling] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [restoreResult, setRestoreResult] = useState<string | null>(null);
  const deviceName = settingsDeviceName(device);
  const appStore = billing === "app-store";
  // A plan bought through a store or by card is managed on that store's or Stripe's page; only the stand-in cancels locally.
  const managedElsewhere = appStore || billing === "card";
  const onCloud = plan?.plan === "cloud";

  const restore = async () => {
    if (!restorePurchases) return;
    setRestoring(true);
    setRestoreResult(null);
    setRestoreResult(restoreNotice(await restorePurchases(), deviceName));
    setRestoring(false);
  };

  if (!SETTINGS_FLAGS.skjaldCloud) return null;

  const signedIn = cloud.status?.signedIn === true;
  const cancel =
    plan?.plan === "cloud" && billing
      ? cancelAction(billing, plan.autoRenews)
      : null;

  const restoreRow = restorePurchases && (
    <ButtonRow
      title="Restore purchases"
      description={
        restoreResult ??
        "Subscribed with this Apple ID on another device? Get Skjald Cloud back here."
      }
      actionLabel={restoring ? "Restoring…" : "Restore"}
      disabled={restoring}
      onAction={() => void restore()}
    />
  );

  return (
    <>
      {billing === "local" && <PlanPreviewLabel className="mb-3" />}
      {!signedIn ? (
        <SettingsCard
          title="Sign in to use Cloud"
          description={CLOUD_PAGE_COPY.signedOut}
        >
          <CloudSignInRows cloud={cloud} device={device} />
          {restoreRow}
        </SettingsCard>
      ) : (
        <>
          <ProcessOnChoice />
          <SettingsCard>
            {isEnterprise(cloud.status) ? (
              <ValueRow
                title={CLOUD_PAGE_COPY.planTitle}
                value="Enterprise · billed by your organisation"
              />
            ) : (
              <ButtonRow
                title={CLOUD_PAGE_COPY.planTitle}
                description={
                  plan?.plan === "cloud" ? (
                    <>
                      {renewalLine(plan.renewsOn, plan.autoRenews, price)}
                      {cancel?.note && (
                        <span className="mt-1 block">{cancel.note}</span>
                      )}
                    </>
                  ) : (
                    (trialLine(cloud.status?.trialWordsLeft) ??
                    CLOUD_PAGE_COPY.planOff)
                  )
                }
                actionLabel={
                  onCloud ? (cancel?.label ?? "Cancel plan") : "Start"
                }
                disabled={plan === null}
                onAction={() => {
                  if (onCloud)
                    return managedElsewhere
                      ? void cancelCloud()
                      : setCancelling(true);
                  paywall.open("plan");
                }}
              />
            )}
            <CloudUsageRows cloud={cloud} device={device} />
            {restoreRow}
          </SettingsCard>
        </>
      )}

      <CloudDevPanel cloud={cloud} />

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
