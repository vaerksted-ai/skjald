'use client';

import React, { useRef } from 'react';
import * as PopoverPrimitive from '@radix-ui/react-popover';
import { Popover, PopoverTrigger } from '@/components/ui/popover';
import { SHARE_COPY_ATTR, ShareContent, shareSurface } from './ShareContent';

/**
 * Share on iPad and Mac (design handoff v4): a 330 px popover under the toolbar's
 * Share button, with the same contents as the phone's sheet. `children` is the
 * button. `sendTo` sends straight to that destination when it opens (⌘↩);
 * `focus="copy"` puts the keyboard on Save a copy (⌘E).
 */
export function SharePopover({
  meetingId,
  tag,
  open,
  onOpenChange,
  sendTo = null,
  focus = 'destinations',
  children,
}: {
  meetingId: string;
  tag: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sendTo?: string | null;
  focus?: 'destinations' | 'copy';
  children: React.ReactNode;
}) {
  const content = useRef<HTMLDivElement>(null);
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverPrimitive.Portal>
        <PopoverPrimitive.Content
          ref={content}
          align="end"
          sideOffset={8}
          collisionPadding={12}
          aria-label="Share"
          onOpenAutoFocus={(event) => {
            const copy = focus === 'copy' ? content.current?.querySelector<HTMLElement>(`[${SHARE_COPY_ATTR}]`) : null;
            if (!copy) return;
            event.preventDefault();
            copy.focus();
          }}
          className={`z-50 w-[330px] max-w-[calc(100vw-24px)] animate-rise rounded-card p-2 ${shareSurface}`}
        >
          <ShareContent meetingId={meetingId} tag={tag} sendTo={sendTo} onNavigate={() => onOpenChange(false)} />
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </Popover>
  );
}
