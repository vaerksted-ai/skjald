'use client';

import { useEffect, useState } from 'react';
import { Check } from 'lucide-react';
import { cn } from '@/lib/utils';
import { SettingsDialog } from './rows/SettingsDialog';

export interface DialogOption {
  value: string;
  label: string;
  /** A line under the label: what choosing it will do. */
  note?: string;
}

/** Long lists (languages) get a search field. */
const SEARCH_FROM = 12;

/**
 * A choice made from a Settings row, in a centred card: one option (picking closes it) or
 * several (each press toggles; Done closes it). Used for the spoken language, the quick-select
 * languages, the outcome language beyond the four chips, and a webhook's tag rule.
 */
export function OptionDialog({
  open,
  onOpenChange,
  title,
  description,
  options,
  selected,
  multiple = false,
  onChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  options: readonly DialogOption[];
  selected: readonly string[];
  multiple?: boolean;
  /** Single: the option picked. Multiple: the option toggled. */
  onChange: (value: string) => void;
}) {
  const [query, setQuery] = useState('');
  useEffect(() => {
    if (!open) setQuery('');
  }, [open]);

  const shown = query.trim()
    ? options.filter((option) => option.label.toLowerCase().includes(query.trim().toLowerCase()))
    : options;

  return (
    <SettingsDialog open={open} onOpenChange={onOpenChange} title={title} description={description}>
      {options.length > SEARCH_FROM && (
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search"
          aria-label={`Search ${title}`}
          className="mb-2 min-h-11 py-2 w-full rounded-[13px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3.5 text-[1rem] text-ink placeholder:text-ink-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
      )}
      <div
        role="listbox"
        aria-label={title}
        aria-multiselectable={multiple || undefined}
        className="max-h-[min(52vh,420px)] overflow-y-auto"
      >
        {shown.length === 0 && <p className="px-1 py-3 text-[0.875rem] text-ink-secondary">Nothing matches.</p>}
        {shown.map((option) => {
          const on = selected.includes(option.value);
          return (
            <button
              key={option.value}
              type="button"
              role="option"
              aria-selected={on}
              onClick={() => {
                onChange(option.value);
                if (!multiple) onOpenChange(false);
              }}
              className={cn(
                'flex min-h-11 w-full items-center gap-3 border-t border-hairline px-1 py-2.5 text-left first:border-t-0',
                'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
              )}
            >
              <span className="min-w-0 flex-1">
                <span className={cn('block text-[0.9375rem]', on ? 'font-semibold text-ink' : 'text-ink')}>
                  {option.label}
                </span>
                {option.note && (
                  <span className="mt-0.5 block text-[0.7812rem] leading-[1.4] text-ink-secondary">{option.note}</span>
                )}
              </span>
              {on && <Check aria-hidden className="h-4 w-4 shrink-0 text-accent" strokeWidth={2.4} />}
            </button>
          );
        })}
      </div>
      {multiple && (
        <button
          type="button"
          onClick={() => onOpenChange(false)}
          className="mt-4 min-h-12 py-2 w-full rounded-field bg-ink text-[0.9688rem] font-semibold text-paper transition-colors hover:bg-ink-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
        >
          Done
        </button>
      )}
    </SettingsDialog>
  );
}
