'use client';

import React from 'react';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { cn } from '@/lib/utils';
import { haptic } from '@/lib/haptics';

export interface GlassTab<K extends string> {
  key: K;
  label: string;
}

/**
 * The session's glass segmented control (Outcome / Transcript / Notes), on Radix
 * Tabs so the arrow keys and `role="tablist"` come with it. A 999 pill with a 3 px
 * inset; each segment is 34 px high, 13/600, and the selected one is `seg-on`.
 * `phone` fills the space between the header's buttons, `desk` is as wide as its
 * labels. It draws only the strip: the screen renders the pane that matches `value`.
 */
export function GlassTabs<K extends string>({
  items,
  value,
  onValueChange,
  variant,
  label,
}: {
  items: GlassTab<K>[];
  value: K;
  onValueChange: (key: K) => void;
  variant: 'desk' | 'phone';
  label: string;
}) {
  const phone = variant === 'phone';
  return (
    <Tabs
      value={value}
      onValueChange={(next) => {
        const item = items.find((i) => i.key === next);
        if (item) {
          haptic('selection');
          onValueChange(item.key);
        }
      }}
      className={phone ? 'min-w-0 flex-1' : undefined}
    >
      <TabsList
        aria-label={label}
        className={cn('glass h-auto gap-[2px] p-[3px] text-ink-muted', phone ? 'flex w-full' : 'inline-flex')}
      >
        {items.map((item) => (
          <TabsTrigger
            key={item.key}
            value={item.key}
            className={cn(
              // The ::after widens the hit area to 44 px without changing the look.
              'press relative min-h-[34px] py-1 rounded-full text-[length:min(0.8125rem,13px)] font-semibold text-ink-muted transition-colors after:absolute after:inset-x-0 after:-inset-y-[5px] after:content-[""]',
              'data-[state=active]:bg-seg-on data-[state=active]:text-ink data-[state=active]:shadow-none',
              phone ? 'min-w-0 flex-1 px-0' : 'px-[18px]',
            )}
          >
            {item.label}
          </TabsTrigger>
        ))}
      </TabsList>
    </Tabs>
  );
}
