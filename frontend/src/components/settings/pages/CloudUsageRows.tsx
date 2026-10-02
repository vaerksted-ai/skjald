'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import { cloudConnectionLine, trialLine, usageFraction, usageNote, usageValue } from '@/lib/cloudState';
import { ConfirmDialog } from '../ConfirmDialog';
import { ButtonRow, MeterRow, ValueRow } from '../rows';

/**
 * The cloud service's side of Settings > Skjald Cloud: connection, hours used this period (a
 * bar), the free time left, and "Disconnect and delete my cloud data". Rows only: the caller
 * puts them in a card. Connecting is automatic (choosing Cloud under Process on), so there is
 * no button for it here and no URL or token field.
 */
export function CloudUsageRows({ cloud, onDisconnected }: { cloud: CloudStatusController; onDisconnected?: () => void }) {
  const { status } = cloud;
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const trial = trialLine(status?.trialSecondsLeft);

  const disconnect = async () => {
    setBusy(true);
    try {
      await cloudService.disconnect();
      toast.success('Disconnected. Your cloud data was deleted.');
      await cloud.refresh();
      onDisconnected?.();
    } catch (e) {
      toast.error('Could not delete your cloud data', { description: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <ValueRow title="Cloud service" value={cloudConnectionLine(status)} />
      {status?.connected && status.usage && (
        <MeterRow
          title="Hours used this period"
          description={usageNote(status.usage)}
          nearLimitDescription={usageNote(status.usage)}
          value={usageValue(status.usage)}
          fraction={usageFraction(status.usage)}
        />
      )}
      {status?.connected && trial && <ValueRow title="Free cloud time" value={trial} />}
      {status?.connected && (
        <ButtonRow
          title="Disconnect and delete my cloud data"
          description="Removes what the cloud holds for this install. Recordings and sessions on this device stay."
          actionLabel={busy ? 'Deleting…' : 'Disconnect'}
          disabled={busy}
          onAction={() => setConfirming(true)}
        />
      )}
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title="Disconnect from Skjald Cloud?"
        body="The cloud deletes everything it holds for this install. Processing goes back to this device. Nothing on this device is lost."
        confirmLabel="Disconnect and delete"
        onConfirm={() => void disconnect()}
      />
    </>
  );
}
