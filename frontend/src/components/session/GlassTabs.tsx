'use client';

import React from 'react';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { cn } from '@/lib/utils';

export interface GlassTab<K extends string> {
  key: K;
  label: string;
}

/**
 * The session's glass segmented control (Outcome / Transcript / Ask), on Radix
 * Tabs so the arrow keys and `role="tablist"` come with it. `toolbar` is the
 * iPad/Mac pill, `phone` the full-width one under the top bar. It draws only
 * the strip: the screen keeps its own content panes and renders the one that
 * matches `value`.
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
  variant: 'toolbar' | 'phone';
  label: string;
}) {
  const phone = variant === 'phone';
  return (
    <Tabs
      value={value}
      onValueChange={(next) => {
        const item = items.find((i) => i.key === next);
        if (item) onValueChange(item.key);
      }}
      className={phone ? 'w-full' : undefined}
    >
      <TabsList
        aria-label={label}
        className={cn(
          'glass h-auto gap-[3px] rounded-full bg-[color:var(--glass)] p-[3px] text-ink-secondary',
          phone ? 'flex w-full' : 'inline-flex',
        )}
      >
        {items.map((item) => (
          <TabsTrigger
            key={item.key}
            value={item.key}
            className={cn(
              // The ::after widens the hit area to 44 px without changing the look.
              'press relative rounded-[9px] font-semibold text-ink-secondary after:absolute after:inset-x-0 after:content-[""]',
              'data-[state=active]:bg-paper data-[state=active]:text-ink data-[state=active]:shadow-[0_1px_2px_rgba(14,13,28,0.12)]',
              phone
                ? 'flex-1 px-0 py-2 text-[14px] after:-inset-y-1'
                : 'px-4 py-[7px] text-[13px] after:-inset-y-[7px]',
            )}
          >
            {item.label}
          </TabsTrigger>
        ))}
      </TabsList>
    </Tabs>
  );
}
