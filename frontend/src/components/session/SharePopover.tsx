'use client';

import React, { useRef } from 'react';
import * as PopoverPrimitive from '@radix-ui/react-popover';
import { Popover, PopoverTrigger } from '@/components/ui/popover';
import { SHARE_FIRST_ATTR, ShareContent, shareSurface } from './ShareContent';

/**
 * Send on iPad and Mac (design handoff v5): a 250 px glass popover under the
 * header's Send button, with the same rows as the phone's sheet. `children` is the
 * button. `sendTo` sends straight to that destination when it opens (⌘↩);
 * `focus="first"` puts the keyboard on the first row (⌘E).
 */
export function SharePopover({
  meetingId,
  open,
  onOpenChange,
  sendTo = null,
  focus = 'default',
  children,
}: {
  meetingId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sendTo?: string | null;
  focus?: 'default' | 'first';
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
          aria-label="Send"
          onOpenAutoFocus={(event) => {
            const first =
              focus === 'first' ? content.current?.querySelector<HTMLElement>(`[${SHARE_FIRST_ATTR}]`) : null;
            if (!first) return;
            event.preventDefault();
            first.focus();
          }}
          className={`z-50 w-[250px] max-w-[calc(100vw-24px)] animate-rise rounded-card-lg p-2 motion-reduce:animate-none ${shareSurface}`}
        >
          <ShareContent meetingId={meetingId} sendTo={sendTo} onDone={() => onOpenChange(false)} />
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </Popover>
  );
}
