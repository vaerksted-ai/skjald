'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { RadioGroup } from 'radix-ui';
import { Check } from 'lucide-react';
import { toast } from 'sonner';
import { cn } from '@/lib/utils';
import {
  privacyService,
  type ErasureMode,
  type ErasureReceipt,
  type ErasureSearch,
} from '@/services/privacyService';
import type { SessionVoice } from '@/services/sessionService';
import { MeterRow, SettingsCard, SettingsIntro, SettingsNote, SettingsRow } from '../rows';
import {
  ERASE_APPLY_NOTE,
  ERASE_HINT,
  ERASE_MIN_LENGTH,
  ERASE_TOO_SHORT,
  applyLabel,
  canApplyErasure,
  erasureConfirmCopy,
  erasureCounts,
  erasureModes,
  heldSentence,
  progressFraction,
  progressLine,
  receiptSentence,
  receiptSkippedLine,
  receiptTitle,
  receiptWhen,
  searchResultLine,
} from '../privacy';
import { ConfirmDialog } from './RetentionDialogs';

/** A search waits this long after the last keystroke, so a name is not looked up letter by letter. */
const SEARCH_DELAY_MS = 300;

/** The owner's own voice is never someone else's request. */
const ME_SPEAKER_ID = 'speaker-me';

/** What was searched, with what it found. `for` is the exact text sent, so a stale answer is recognisable. */
interface SearchState {
  for: string;
  result: ErasureSearch;
}

const CHIP =
  'press relative rounded-full border-[0.5px] px-3.5 py-[9px] text-[0.875rem] font-semibold text-fg transition-colors before:absolute before:inset-x-0 before:-inset-y-[5px] before:content-[""] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * Settings > Privacy > Remove a person (prototype `removal`, "Someone asked to be removed").
 * Pick who asked: a chip for each voice that has a name, with the number of meetings it is in, or
 * "Someone else" to type a name. Then how far to go (three modes, a radio each), and a pink
 * button that says what will happen to how many meetings. The name is searched as it is chosen
 * (`api_erasure_search`); nothing changes until the confirmation dialog is answered, then
 * `api_erasure_apply` does the work and reports `erasure-progress`. The name lives only in this
 * component's state: it is cleared when the request is done, is never logged and never leaves
 * the device. A receipt keeps counts and dates.
 */
export function ErasePage() {
  const [voices, setVoices] = useState<SessionVoice[] | null>(null);
  const [chosen, setChosen] = useState<string | 'other'>('other');
  const [name, setName] = useState('');
  const [search, setSearch] = useState<SearchState | null>(null);
  const [mode, setMode] = useState<ErasureMode>('replace');
  const [confirming, setConfirming] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [done, setDone] = useState<ErasureReceipt | null>(null);
  const [receipts, setReceipts] = useState<ErasureReceipt[]>([]);

  const trimmed = name.trim();
  const applying = progress !== null;
  const people = useMemo(
    () => (voices ?? []).filter((v) => v.named && v.id !== ME_SPEAKER_ID && v.name.trim().length >= ERASE_MIN_LENGTH),
    [voices],
  );

  const loadReceipts = useCallback(() => {
    privacyService.listErasureReceipts().then(setReceipts).catch(() => toast.error('Could not load the receipts.'));
  }, []);
  useEffect(loadReceipts, [loadReceipts]);

  useEffect(() => {
    invoke<SessionVoice[]>('api_list_voices')
      .then((list) => {
        setVoices(list);
        // Nobody is named yet: the only way in is a typed name.
        if (!list.some((v) => v.named && v.id !== ME_SPEAKER_ID)) setChosen('other');
      })
      .catch(() => setVoices([]));
  }, []);

  useEffect(
    () => privacyService.onErasureProgress((p) => setProgress((prev) => (prev ? { done: p.done, total: p.total } : prev))),
    [],
  );

  // Look the name up once it settles. An answer for an earlier text is dropped.
  useEffect(() => {
    if (trimmed.length < ERASE_MIN_LENGTH) {
      setSearch(null);
      return;
    }
    let stale = false;
    const timer = setTimeout(() => {
      privacyService
        .searchErasure(trimmed)
        .then((result) => {
          if (!stale) setSearch({ for: trimmed, result });
        })
        .catch(() => {
          if (!stale) toast.error('The search could not run.');
        });
    }, SEARCH_DELAY_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [trimmed]);

  // Numbers count only for the text that is in play now.
  const current = search && search.for === trimmed ? search.result : null;
  const counts = useMemo(() => erasureCounts(current), [current]);
  const modes = useMemo(() => erasureModes(counts.matched), [counts.matched]);
  const canApply = current !== null && canApplyErasure(counts);
  const confirmCopy = search && current ? erasureConfirmCopy(mode, search.for, counts) : null;

  let resultLine: string;
  if (!trimmed) resultLine = ERASE_HINT;
  else if (trimmed.length < ERASE_MIN_LENGTH) resultLine = ERASE_TOO_SHORT;
  else if (current) resultLine = searchResultLine(current);
  else resultLine = 'Searching…';

  const pick = (voiceId: string | 'other', voiceName: string) => {
    setChosen(voiceId);
    setName(voiceName);
    setDone(null);
  };

  const apply = async () => {
    if (!search || !current) return;
    setProgress({ done: 0, total: counts.sessions });
    try {
      const receipt = await privacyService.applyErasure(search.for, mode);
      setDone(receipt);
      // The request is over: the name is not needed, so it is not kept.
      setName('');
      setChosen('other');
      setSearch(null);
      loadReceipts();
      invoke<SessionVoice[]>('api_list_voices').then(setVoices).catch(() => {});
    } catch (e) {
      // Shown, not logged. The backend's messages carry counts, never the name.
      toast.error(e instanceof Error ? e.message : String(e));
      loadReceipts();
    } finally {
      setProgress(null);
    }
  };

  return (
    <>
      <SettingsIntro>Pick who asked, then how far to go. Nothing here can be undone.</SettingsIntro>

      <div role="radiogroup" aria-label="Who asked" className="flex flex-wrap gap-2">
        {people.map((voice) => {
          const on = chosen === voice.id;
          return (
            <button
              key={voice.id}
              type="button"
              role="radio"
              aria-checked={on}
              disabled={applying}
              onClick={() => pick(voice.id, voice.name)}
              className={cn(CHIP, on ? 'border-pink bg-pink/20' : 'border-glass-edge bg-glass')}
            >
              {voice.name}
              <span className="font-normal text-dim"> · {voice.sessions}</span>
            </button>
          );
        })}
        <button
          type="button"
          role="radio"
          aria-checked={chosen === 'other'}
          disabled={applying}
          onClick={() => pick('other', '')}
          className={cn(
            CHIP,
            chosen === 'other' ? 'border-pink bg-pink/20' : 'border-dashed border-glass-edge text-cyan',
          )}
        >
          {people.length > 0 ? 'Someone else' : 'A name'}
        </button>
      </div>

      {chosen === 'other' && (
        <input
          type="text"
          value={name}
          onChange={(e) => {
            setName(e.target.value);
            setDone(null);
          }}
          placeholder="Their name"
          aria-label="Their name"
          disabled={applying}
          className="mt-3 min-h-11 py-2 w-full rounded-field border-[0.5px] border-glass-edge bg-glass px-3.5 text-[1rem] text-fg placeholder:text-dim focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
        />
      )}
      <p aria-live="polite" className="mt-2.5 text-[0.8125rem] leading-[1.5] text-ink-muted">
        {resultLine}
      </p>

      <RadioGroup.Root
        aria-label="How far to go"
        value={mode}
        onValueChange={(value) => {
          setMode(value as ErasureMode);
          setDone(null);
        }}
        disabled={applying}
        className="mt-6 divide-y divide-rule border-y border-rule"
      >
        {modes.map((option) => (
          <RadioGroup.Item
            key={option.mode}
            value={option.mode}
            className="group flex min-h-11 w-full items-start gap-3.5 py-[15px] text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
          >
            <span
              aria-hidden
              className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border-[1.5px] border-glass-edge text-on-sunset group-data-[state=checked]:border-pink group-data-[state=checked]:bg-pink"
            >
              <Check className="hidden h-[11px] w-[11px] group-data-[state=checked]:block" strokeWidth={3} />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block text-row-title text-fg">{option.label}</span>
              <span className="mt-[3px] block text-[0.8438rem] leading-[1.45] text-ink-muted [text-wrap:pretty]">
                {option.description}
              </span>
            </span>
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>

      {counts.matched > 0 && <SettingsNote>{heldSentence(counts.held)}</SettingsNote>}

      <div className="mt-6">
        {progress ? (
          <SettingsCard>
            <MeterRow
              title="Working"
              value={progressLine(progress.done, progress.total)}
              fraction={progressFraction(progress.done, progress.total)}
            />
          </SettingsCard>
        ) : done ? (
          <SettingsCard>
            <SettingsRow
              title="Done"
              description={receiptSentence(done)}
              control={
                <span className="flex min-h-11 shrink-0 items-center gap-1.5 text-[0.8125rem] font-semibold text-ink-secondary">
                  <Check aria-hidden className="h-3.5 w-3.5" strokeWidth={2.4} />
                  Receipt saved
                </span>
              }
            />
          </SettingsCard>
        ) : (
          <button
            type="button"
            disabled={!canApply}
            onClick={() => setConfirming(true)}
            className="press min-h-[54px] py-2 w-full rounded-full bg-pink-solid text-[1rem] font-semibold text-on-sunset transition-opacity hover:bg-pink-solid/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-40"
          >
            {applyLabel(mode, counts)}
          </button>
        )}
      </div>
      <p className="mt-3 text-center text-[0.8125rem] leading-[1.5] text-dim">{ERASE_APPLY_NOTE}</p>

      {receipts.length > 0 && (
        <SettingsCard
          className="mt-8"
          title="Receipts"
          description="What was done and when. A receipt keeps counts and dates, never the name that was searched."
        >
          {receipts.map((receipt) => {
            const skipped = receiptSkippedLine(receipt);
            return (
              <SettingsRow
                key={receipt.id}
                title={receiptTitle(receipt.mode)}
                description={
                  <>
                    {receiptSentence(receipt)}
                    {skipped && <span className="mt-1 block">{skipped}</span>}
                  </>
                }
                control={<span className="shrink-0 font-mono text-[0.75rem] text-dim">{receiptWhen(receipt.appliedAt)}</span>}
              />
            );
          })}
        </SettingsCard>
      )}

      {confirmCopy && (
        <ConfirmDialog
          open={confirming}
          {...confirmCopy}
          onKeep={() => setConfirming(false)}
          onConfirm={() => {
            setConfirming(false);
            void apply();
          }}
        />
      )}
    </>
  );
}
