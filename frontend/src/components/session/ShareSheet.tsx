'use client';

import React from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { usePresentation } from '@/components/ios/presentation';
import { ShareContent, shareSurface } from './ShareContent';

/**
 * Send on iPhone (design handoff v5): a bottom sheet with a 30 px top radius over
 * the scrim, holding the same rows as the iPad/Mac popover. Opened from a
 * session's Send button, and from a session's row in the list, where the iPad/Mac
 * shell shows it as a centred card. `tag` is unused now that the rows no longer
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
        <DialogPrimitive.Overlay className="fixed inset-0 z-[60] animate-fade bg-scrim" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          className={
            card
              ? `fixed inset-0 z-[60] m-auto h-fit w-[300px] max-w-[calc(100%-32px)] animate-rise rounded-[22px] p-2 ${shareSurface}`
              : `fixed inset-x-0 bottom-0 z-[60] max-h-[calc(100dvh-60px)] animate-sheet overflow-y-auto rounded-t-sheet px-3 pt-4 ${shareSurface}`
          }
          style={card ? undefined : { paddingBottom: 'calc(env(safe-area-inset-bottom) + 14px)' }}
        >
          <DialogPrimitive.Title className="sr-only">Send</DialogPrimitive.Title>
          {!card && <div aria-hidden className="mx-auto mb-3 h-1 w-[38px] rounded-full bg-fg/20" />}
          {meetingId !== null && <ShareContent meetingId={meetingId} onDone={onClose} />}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
