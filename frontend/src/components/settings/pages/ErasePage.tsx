'use client';

import { useCallback, useEffect, useId, useMemo, useState } from 'react';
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
import { ButtonRow, InputRow, MeterRow, SettingsCard, SettingsRow } from '../rows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';
import {
  ERASE_APPLY_NOTE,
  ERASE_APPLY_TITLE,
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

/** What was searched, with what it found. `for` is the exact text sent, so a stale answer is recognisable. */
interface SearchState {
  for: string;
  result: ErasureSearch;
}

/** Same look as a row's action button; a radio, so the choice is announced as one of three. */
const CHOICE_BUTTON = cn(
  'press relative shrink-0 whitespace-nowrap rounded-[10px] border-[0.5px] px-[13px] py-[7px] text-[13px] font-semibold transition-colors before:absolute before:inset-x-0 before:-inset-y-[6px] before:content-[""]',
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background',
  'border-ink/20 bg-lift/70 text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] hover:border-ink/40 hover:bg-paper',
  'disabled:pointer-events-none disabled:opacity-50',
  'data-[state=checked]:border-accent data-[state=checked]:bg-accent-soft',
);

function ModeRow({
  mode,
  label,
  description,
  selected,
}: {
  mode: ErasureMode;
  label: string;
  description: string;
  selected: boolean;
}) {
  const id = useId();
  return (
    <SettingsRow
      title={label}
      description={description}
      titleId={`${id}-t`}
      descriptionId={`${id}-d`}
      control={
        <RadioGroup.Item
          id={`${id}-b`}
          value={mode}
          aria-labelledby={`${id}-b ${id}-t`}
          aria-describedby={`${id}-d`}
          className={CHOICE_BUTTON}
        >
          {selected ? 'Selected' : 'Choose'}
        </RadioGroup.Item>
      }
    />
  );
}

/**
 * Settings > Privacy & data > Someone asked to be removed (design rows in the prototype's
 * `erase`). The name is searched as it is typed (`api_erasure_search`); nothing changes until
 * the confirmation dialog is answered, then `api_erasure_apply` does the work and reports
 * `erasure-progress`. The name lives only in this component's state: it is cleared when the
 * request is done, is never logged and never leaves the device. A receipt keeps counts and dates.
 */
export function ErasePage() {
  const { device } = useSettingsNav();
  const deviceName = settingsDeviceName(device);

  const [name, setName] = useState('');
  const [search, setSearch] = useState<SearchState | null>(null);
  const [mode, setMode] = useState<ErasureMode>('replace');
  const [confirming, setConfirming] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [done, setDone] = useState<ErasureReceipt | null>(null);
  const [receipts, setReceipts] = useState<ErasureReceipt[]>([]);

  const trimmed = name.trim();
  const applying = progress !== null;

  const loadReceipts = useCallback(() => {
    privacyService.listErasureReceipts().then(setReceipts).catch(() => toast.error('Could not load the receipts.'));
  }, []);
  useEffect(loadReceipts, [loadReceipts]);

  useEffect(
    () => privacyService.onErasureProgress((p) => setProgress((prev) => (prev ? { done: p.done, total: p.total } : prev))),
    [],
  );

  // Look the name up once typing pauses. An answer for an earlier text is dropped.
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

  // Numbers count only for the text that is in the field now.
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

  const apply = async () => {
    if (!search || !current) return;
    setProgress({ done: 0, total: counts.sessions });
    try {
      const receipt = await privacyService.applyErasure(search.for, mode);
      setDone(receipt);
      // The request is over: the name is not needed, so it is not kept.
      setName('');
      setSearch(null);
      loadReceipts();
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
      <SettingsCard title="Who asked" description={`Find every place a person appears. The search runs on this ${deviceName}.`}>
        <InputRow
          title="Name"
          description={<span aria-live="polite">{resultLine}</span>}
          value={name}
          onChange={(value) => {
            setName(value);
            setDone(null);
          }}
          placeholder="Their name"
          disabled={applying}
        />
      </SettingsCard>

      <SettingsCard title="How far to go">
        <RadioGroup.Root
          aria-label="How far to go"
          value={mode}
          onValueChange={(value) => {
            setMode(value as ErasureMode);
            setDone(null);
          }}
          disabled={applying}
          className="divide-y divide-ink/10"
        >
          {modes.map((option) => (
            <ModeRow key={option.mode} {...option} selected={mode === option.mode} />
          ))}
        </RadioGroup.Root>
      </SettingsCard>

      <SettingsCard title="Confirm" description={heldSentence(counts.held)}>
        {progress ? (
          <MeterRow
            title="Working"
            value={progressLine(progress.done, progress.total)}
            fraction={progressFraction(progress.done, progress.total)}
          />
        ) : done ? (
          <SettingsRow
            title="Done"
            description={receiptSentence(done)}
            control={
              <span className="flex min-h-11 shrink-0 items-center gap-1.5 text-[13px] font-semibold text-ink-secondary">
                <Check aria-hidden className="h-3.5 w-3.5" strokeWidth={2.4} />
                Receipt saved
              </span>
            }
          />
        ) : (
          <ButtonRow
            title={ERASE_APPLY_TITLE}
            description={ERASE_APPLY_NOTE}
            actionLabel={applyLabel(mode, counts)}
            variant={mode === 'replace' ? 'default' : 'destructive'}
            disabled={!canApply}
            onAction={() => setConfirming(true)}
          />
        )}
      </SettingsCard>

      {receipts.length > 0 && (
        <SettingsCard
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
                control={<span className="shrink-0 font-mono text-[12px] text-ink-muted">{receiptWhen(receipt.appliedAt)}</span>}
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
