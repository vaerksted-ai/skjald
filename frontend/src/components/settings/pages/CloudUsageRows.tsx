'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import {
  cloudConnectionLine,
  deleteAccountNotice,
  isEnterprise,
  subscriptionLine,
  usageFraction,
  usageNote,
  usageValue,
} from '@/lib/cloudState';
import { ConfirmDialog } from '../ConfirmDialog';
import { ButtonRow, MeterRow } from '../rows';
import { DeleteAccountDialog } from './DeleteAccountDialog';

/**
 * The signed-in pieces of Settings > Skjald Cloud, one export each so the page places them: who is signed in
 * with Sign out (the top of the page), the words used this month, and deleting the cloud account (the bottom).
 * Rows only: the caller puts them in a card.
 */

/** "Personal Cloud · renews on 1 August", "Enterprise · billed by your organisation", "Free trial", "Beta key". */
export function accountPlanLine(status: NonNullable<CloudStatusController['status']>): string {
  if (status.organization) return `${status.organization.name} · billed by your organisation`;
  if (isEnterprise(status)) return 'Enterprise · billed by your organisation';
  const renewal = subscriptionLine(status.subscription);
  const line = cloudConnectionLine(status);
  return renewal && status.tier ? `${status.tier.name} · ${renewal}` : line;
}

/** Who is signed in, which plan they are on, and Sign out. */
export function CloudAccountRow({ cloud, onSignedOut }: { cloud: CloudStatusController; onSignedOut?: () => void }) {
  const { status } = cloud;
  const [busy, setBusy] = useState(false);
  if (!status?.signedIn) return null;

  const signOut = async () => {
    setBusy(true);
    try {
      await cloudService.signOut();
      await cloud.refresh();
      onSignedOut?.();
    } catch (e) {
      toast.error('Could not sign out', { description: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <ButtonRow
      title={status.tokenKind === 'static' ? 'Beta key' : (status.account?.email ?? 'Signed in with Apple')}
      description={accountPlanLine(status)}
      actionLabel="Sign out"
      disabled={busy}
      onAction={() => void signOut()}
    />
  );
}

/** Words used this month; nothing until the service has reported usage. */
export function CloudUsageMeter({ cloud }: { cloud: CloudStatusController }) {
  const usage = cloud.status?.usage;
  if (!usage) return null;
  return (
    <MeterRow
      title="Words used this month"
      description={usageNote(usage)}
      nearLimitDescription={usageNote(usage)}
      value={usageValue(usage)}
      fraction={usageFraction(usage)}
    />
  );
}

/** Erases the service's copy; not offered for a beta key (it has no account). */
export function CloudDeleteRow({
  cloud,
  onSignedOut,
  typedConfirmation = false,
}: {
  cloud: CloudStatusController;
  onSignedOut?: () => void;
  /** Ask for a typed phrase (Settings > Account) instead of a single confirm. */
  typedConfirmation?: boolean;
}) {
  const { status } = cloud;
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  if (!status?.signedIn || status.tokenKind === 'static') return null;

  const deleteAccount = async () => {
    setBusy(true);
    try {
      const result = await cloudService.deleteAccount();
      toast.success(deleteAccountNotice(result));
      await cloud.refresh();
      onSignedOut?.();
    } catch (e) {
      toast.error('Could not delete your cloud account', { description: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <ButtonRow
        title="Delete my cloud account and data"
        description="Erases your account and what the cloud holds for it. Nothing on this device is lost. Cancel an App Store subscription in iOS Settings."
        actionLabel={busy ? 'Deleting…' : 'Delete'}
        variant="destructive"
        disabled={busy}
        onAction={() => setConfirming(true)}
      />
      {typedConfirmation ? (
        <DeleteAccountDialog open={confirming} onOpenChange={setConfirming} onConfirm={() => void deleteAccount()} />
      ) : (
        <ConfirmDialog
          open={confirming}
          onOpenChange={setConfirming}
          title="Delete your cloud account?"
          body="The cloud erases your account, your plan's link to it and any meetings it still holds. Processing goes back to this device. Nothing on this device is lost."
          confirmLabel="Delete account and data"
          onConfirm={() => void deleteAccount()}
        />
      )}
    </>
  );
}
