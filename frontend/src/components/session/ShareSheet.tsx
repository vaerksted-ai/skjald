'use client';

import React from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { usePresentation } from '@/components/ios/presentation';
import { ShareContent, shareSurface } from './ShareContent';

/**
 * Share on iPhone (design handoff v4): a bottom sheet with a 24 px top radius
 * over a dimmed backdrop, holding the same contents as the iPad/Mac popover.
 * Opened from a session's Share button, and from a session's row in the list
 * (swipe or context strip), where the iPad/Mac shell shows it as a centred card.
 */
export function ShareSheet({
  open,
  meetingId,
  tag,
  onClose,
}: {
  open: boolean;
  meetingId: string | null;
  tag: string | null;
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
              ? `fixed inset-0 z-[60] m-auto h-fit w-[360px] max-w-[calc(100%-32px)] animate-rise rounded-[22px] p-2.5 ${shareSurface}`
              : `fixed inset-x-0 bottom-0 z-[60] max-h-[calc(100dvh-60px)] animate-rise overflow-y-auto rounded-t-sheet px-3 pt-3.5 ${shareSurface}`
          }
          style={card ? undefined : { paddingBottom: 'calc(env(safe-area-inset-bottom) + 14px)' }}
        >
          <DialogPrimitive.Title className="sr-only">Share</DialogPrimitive.Title>
          {meetingId !== null && <ShareContent meetingId={meetingId} tag={tag} onNavigate={onClose} />}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
