'use client';

import React, { useId } from 'react';
import { useRouter } from 'next/navigation';
import { Destination } from '@/services/sessionService';
import { Switch } from '@/components/ui/switch';
import { deviceKindNow, deviceWordNow } from '@/hooks/usePlatform';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import {
  COPY_FORMATS,
  CopyFormat,
  CopyState,
  RowState,
  copyStateLabel,
  rowOf,
  rowStateLabel,
  rowSubtitle,
  shareNote,
} from './shareState';
import { useShare } from './useShare';

const focusRing = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent';
const spinner = 'shrink-0 animate-spinner rounded-full border-[2.2px] border-accent border-r-transparent';

/** The attribute the popover looks for to move focus to Save a copy (⌘E). */
export const SHARE_COPY_ATTR = 'data-share-copy';

/**
 * Share's surface: the popover and the sheet. `paper` at .97 with the blur; solid
 * paper under Reduce Transparency (as the other desk glass surfaces).
 */
export const shareSurface = `border-[0.5px] border-ink/[0.16] bg-paper/[0.97] text-ink shadow-[0_20px_50px_rgba(32,31,27,0.18)] backdrop-blur-[30px] backdrop-saturate-[1.8] outline-none ${deskReducedTransparency}`;

function DestinationRow({
  d,
  tag,
  row,
  touch,
  onPress,
}: {
  d: Destination;
  tag: string | null;
  row: RowState;
  touch: boolean;
  onPress: () => void;
}) {
  const state = rowStateLabel(row);
  return (
    <button
      type="button"
      onClick={onPress}
      aria-busy={row.kind === 'sending'}
      className={`relative flex min-h-[50px] w-full items-center gap-[11px] rounded-[10px] p-2.5 text-left transition-colors hover:bg-surface/90 active:bg-surface/90 ${focusRing}`}
    >
      <span
        aria-hidden
        className="flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-[9px] bg-ink text-[13px] font-bold text-paper"
      >
        {d.name.charAt(0).toUpperCase()}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[14px] font-semibold text-ink">{d.name}</span>
        <span className="mt-px block text-[12px] leading-[1.4] text-ink-secondary">
          {rowSubtitle(d, tag, row, touch)}
        </span>
      </span>
      {row.kind === 'sending' ? (
        <span role="status" aria-label="Sending" className={`h-3.5 w-3.5 ${spinner}`} />
      ) : (
        <span
          className={`shrink-0 text-[12.5px] font-semibold ${row.kind === 'failed' ? 'text-signal' : 'text-accent'}`}
        >
          {state}
        </span>
      )}
    </button>
  );
}

function CopyButton({
  label,
  copy,
  format,
  first,
  onPress,
}: {
  label: string;
  copy: CopyState;
  format: CopyFormat;
  first: boolean;
  onPress: () => void;
}) {
  const busy = copy?.format === format && copy.phase === 'busy';
  return (
    <button
      type="button"
      onClick={onPress}
      aria-busy={busy}
      {...(first ? { [SHARE_COPY_ATTR]: '' } : {})}
      className={`relative flex items-center justify-between gap-1.5 rounded-[10px] border-[0.5px] border-ink/[0.14] bg-white/70 px-[11px] py-[9px] text-[13.5px] font-semibold text-ink transition-colors after:absolute after:-inset-y-[3.5px] after:inset-x-0 after:content-[''] hover:border-ink/40 active:border-ink/40 dark:bg-surface/70 ${focusRing}`}
    >
      <span>{label}</span>
      {busy ? (
        <span role="status" aria-label="Saving" className={`h-3 w-3 ${spinner}`} />
      ) : (
        <span className="text-[11.5px] font-semibold text-accent">{copyStateLabel(copy, format)}</span>
      )}
    </button>
  );
}

/**
 * What Share holds (design handoff v4), the same on the iPad/Mac popover and the
 * iPhone sheet: one row per destination (one tap sends; the row then says Sent,
 * or Retry with what went wrong), then Save a copy - a Names switch and PDF,
 * Word, Markdown and Email recap. `onNavigate` closes the surface when a link
 * inside it leaves for another screen.
 */
export function ShareContent({
  meetingId,
  tag,
  sendTo = null,
  onNavigate,
}: {
  meetingId: string;
  tag: string | null;
  sendTo?: string | null;
  onNavigate: () => void;
}) {
  const router = useRouter();
  const namesId = useId();
  const { destinations, rows, press, names, setNames, copy, saveCopy } = useShare({ meetingId, sendTo });
  const kind = deviceKindNow();
  const touch = kind === 'iphone' || kind === 'ipad';
  const device = kind === 'iphone' ? 'iPhone' : deviceWordNow();

  return (
    <>
      <div className="px-2.5 pb-1 pt-2 text-[12.5px] text-ink-secondary">
        Send the outcome · the recording stays here
      </div>
      <div role="group" aria-label="Destinations">
        {destinations?.length === 0 && (
          <div className="px-2.5 py-2.5">
            <div className="text-[14px] font-semibold text-ink">No destination yet</div>
            <button
              type="button"
              onClick={() => {
                onNavigate();
                router.push('/settings');
              }}
              className={`relative mt-px text-[12px] font-semibold text-accent after:absolute after:-inset-x-2 after:-inset-y-3 after:content-[''] hover:text-accent-hover ${focusRing}`}
            >
              Add one in Settings
            </button>
          </div>
        )}
        {destinations?.map((d) => (
          <DestinationRow
            key={d.id}
            d={d}
            tag={tag}
            row={rowOf(rows, d.id)}
            touch={touch}
            onPress={() => press(d)}
          />
        ))}
      </div>

      <div aria-hidden className="mx-1 my-1.5 h-px bg-hairline" />

      <div className="flex items-center justify-between px-2.5 pb-1 pt-2">
        <span className="text-[12.5px] text-ink-secondary">Save a copy</span>
        <label
          htmlFor={namesId}
          className="relative flex cursor-pointer items-center gap-2 text-[12.5px] text-ink after:absolute after:-inset-x-1.5 after:-inset-y-3 after:content-['']"
        >
          <span>Names</span>
          <Switch id={namesId} size="sm" checked={names} onCheckedChange={setNames} />
        </label>
      </div>
      <div role="group" aria-label="Save a copy" className="grid grid-cols-2 gap-1 px-0.5 pb-0.5 pt-1">
        {COPY_FORMATS.map(({ key, label }, i) => (
          <CopyButton
            key={key}
            label={label}
            format={key}
            copy={copy}
            first={i === 0}
            onPress={() => saveCopy(key)}
          />
        ))}
      </div>
      <div aria-live="polite" className="px-2.5 pb-1.5 pt-[9px] text-[11.5px] leading-[1.45] text-ink-secondary">
        {shareNote(names, device)}
      </div>
    </>
  );
}
