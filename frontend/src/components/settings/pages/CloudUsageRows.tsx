'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import {
  cloudConnectionLine,
  deleteAccountNotice,
  subscriptionLine,
  tierWordsLine,
  trialLine,
  usageFraction,
  usageNote,
  usageValue,
} from '@/lib/cloudState';
import type { DeviceKind } from '@/hooks/usePlatform';
import { ConfirmDialog } from '../ConfirmDialog';
import { ButtonRow, MeterRow, ValueRow } from '../rows';
import { CloudSignInRows } from './CloudSignInRows';

/**
 * The cloud service's side of Settings > Skjald Cloud. Signed out: the sign-in rows. Signed in:
 * the account (email, plan, words used this month as a bar, free words left, renewal), "Sign
 * out", and "Delete my cloud account and data" (the service's copy; recordings and sessions on
 * this device stay). Rows only: the caller puts them in a card.
 */
export function CloudUsageRows({
  cloud,
  device,
  onSignedOut,
}: {
  cloud: CloudStatusController;
  device: DeviceKind;
  onSignedOut?: () => void;
}) {
  const { status } = cloud;
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const trial = trialLine(status?.trialWordsLeft);

  if (!status || !status.signedIn) {
    return <CloudSignInRows cloud={cloud} device={device} />;
  }

  const beta = status.tokenKind === 'static';
  const renewal = subscriptionLine(status.subscription);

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
      {!beta && <ValueRow title="Account" value={status.account?.email ?? 'Signed in with Apple'} />}
      <ValueRow title="Plan" value={cloudConnectionLine(status)} />
      {tierWordsLine(status.tier) && <ValueRow title="Included" value={tierWordsLine(status.tier) ?? ''} />}
      {renewal && <ValueRow title="Subscription" value={renewal} />}
      {status.usage && (
        <MeterRow
          title="Words used this month"
          description={usageNote(status.usage)}
          nearLimitDescription={usageNote(status.usage)}
          value={usageValue(status.usage)}
          fraction={usageFraction(status.usage)}
        />
      )}
      {trial && <ValueRow title="Free trial" value={trial} />}
      <ButtonRow
        title="Sign out"
        description="Processing goes back to this device until you sign in again. Your plan stays with your account."
        actionLabel="Sign out"
        disabled={busy}
        onAction={() => void signOut()}
      />
      {!beta && (
        <ButtonRow
          title="Delete my cloud account and data"
          description="Erases your account and everything the cloud holds for it. Recordings and sessions on this device stay. It does not cancel an App Store subscription: do that in iOS Settings."
          actionLabel={busy ? 'Deleting…' : 'Delete'}
          variant="destructive"
          disabled={busy}
          onAction={() => setConfirming(true)}
        />
      )}
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title="Delete your cloud account?"
        body="The cloud erases your account, your plan's link to it and any meetings it still holds. Processing goes back to this device. Nothing on this device is lost."
        confirmLabel="Delete account and data"
        onConfirm={() => void deleteAccount()}
      />
    </>
  );
}
