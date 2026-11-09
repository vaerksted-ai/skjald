'use client';

import React from 'react';
import { Dialog } from 'radix-ui';

/**
 * A centred card over a scrim for a choice made from a Settings row (the microphone list).
 * Radix gives it the focus trap, Escape and the dialog roles. The card is solid paper, not
 * glass, so Reduce Transparency has nothing to swap.
 */
export function SettingsDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  children: React.ReactNode;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[70] animate-fade bg-scrim" />
        <Dialog.Content
          className="fixed left-1/2 top-1/2 z-[71] max-h-[calc(100%-48px)] w-[calc(100%-32px)] max-w-[440px] -translate-x-1/2 -translate-y-1/2 animate-rise overflow-y-auto rounded-[22px] border-[0.5px] border-ink/[0.18] bg-paper p-[22px] shadow-[0_30px_80px_rgba(14,13,28,0.3),inset_0_1px_0_rgba(255,255,255,0.9)] focus-visible:outline-none"
        >
          <Dialog.Title className="text-[1.25rem] font-bold leading-[1.2] tracking-[-0.025em] text-ink">{title}</Dialog.Title>
          {description ? (
            <Dialog.Description className="mt-2 text-[0.875rem] leading-normal text-ink-secondary">
              {description}
            </Dialog.Description>
          ) : (
            <Dialog.Description className="sr-only">{title}</Dialog.Description>
          )}
          <div className="mt-4">{children}</div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
