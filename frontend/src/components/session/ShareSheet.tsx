'use client';

import React from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { usePresentation } from '@/components/ios/presentation';
import { ShareContent, shareSurface } from './ShareContent';

/**
 * Send on iPhone (design handoff v5): a 240 px glass popover anchored top right
 * (top 108, right 16) with no scrim, holding the same rows as the iPad/Mac popover.
 * Where the iPad/Mac shell presents dialogs it is a centred card. `tag` is unused now that the rows no longer
 * mention tag rules; it stays so the list's callers are unchanged.
 */
export function ShareSheet({
  open,
  meetingId,
  onClose,
}: {
  open: boolean;
  meetingId: string | null;
  tag?: string | null;
  onClose: () => void;
}) {
  const card = usePresentation() === 'dialog';
  return (
    <DialogPrimitive.Root open={open && meetingId !== null} onOpenChange={(next) => !next && onClose()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className={card ? 'fixed inset-0 z-[60] animate-fade bg-scrim' : 'fixed inset-0 z-[60]'} />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          className={
            card
              ? `fixed inset-0 z-[60] m-auto h-fit w-[300px] max-w-[calc(100%-32px)] animate-rise rounded-[22px] p-2 ${shareSurface}`
              : `fixed right-4 z-[60] w-[240px] max-w-[calc(100vw-32px)] animate-rise rounded-[22px] p-2 ${shareSurface}`
          }
          style={card ? undefined : { top: 'max(108px, calc(env(safe-area-inset-top) + 52px))' }}
        >
          <DialogPrimitive.Title className="sr-only">Send</DialogPrimitive.Title>
          {meetingId !== null && <ShareContent meetingId={meetingId} onDone={onClose} />}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
