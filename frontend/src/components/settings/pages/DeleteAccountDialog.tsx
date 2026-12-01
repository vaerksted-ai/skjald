'use client';

import { useEffect, useState } from 'react';
import { RowButton } from '../rows';
import { SettingsDialog } from '../rows/SettingsDialog';
import { ACCOUNT_COPY, DELETE_ACCOUNT_PHRASE, accountPhraseMatches, deleteAccountTypeLine } from '../account';

/** Deleting the cloud account in two steps, like "Delete everything": what happens, then the typed phrase. */
export function DeleteAccountDialog({
  open,
  onOpenChange,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onConfirm: () => void;
}) {
  const [step, setStep] = useState<'ask' | 'type'>('ask');
  const [typed, setTyped] = useState('');

  useEffect(() => {
    if (!open) return;
    setStep('ask');
    setTyped('');
  }, [open]);

  const run = () => {
    if (!accountPhraseMatches(typed)) return;
    onOpenChange(false);
    onConfirm();
  };

  return (
    <SettingsDialog
      open={open}
      onOpenChange={onOpenChange}
      title="Delete your cloud account?"
      description={step === 'ask' ? `${ACCOUNT_COPY.deleteBody} ${ACCOUNT_COPY.deleteNotDone}` : deleteAccountTypeLine()}
    >
      {step === 'ask' ? (
        <div className="flex justify-end gap-2.5">
          <RowButton onClick={() => onOpenChange(false)}>Keep</RowButton>
          <RowButton variant="destructive" onClick={() => setStep('type')}>
            Continue
          </RowButton>
        </div>
      ) : (
        <>
          <input
            type="text"
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') run();
            }}
            placeholder={DELETE_ACCOUNT_PHRASE}
            aria-label={`Type ${DELETE_ACCOUNT_PHRASE} to confirm`}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            autoFocus
            className="mb-4 h-11 w-full rounded-field border-[0.5px] border-glass-edge bg-glass px-3.5 text-[length:max(1rem,16px)] text-fg placeholder:text-dim focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          />
          <div className="flex justify-end gap-2.5">
            <RowButton onClick={() => onOpenChange(false)}>Keep</RowButton>
            <RowButton variant="destructive" disabled={!accountPhraseMatches(typed)} onClick={run}>
              Delete account and data
            </RowButton>
          </div>
        </>
      )}
    </SettingsDialog>
  );
}
