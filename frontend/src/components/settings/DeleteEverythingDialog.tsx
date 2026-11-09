'use client';

import { useEffect, useState } from 'react';
import { deviceWordNow } from '@/hooks/usePlatform';
import { privacyService, type WipeReport } from '@/services/privacyService';
import { RowButton } from './rows';
import { SettingsDialog } from './rows/SettingsDialog';
import { DELETE_EVERYTHING_PHRASE, deleteEverythingBody, phraseMatches, progressFraction, progressLine, wipeSummary } from './privacy';

type Step = 'ask' | 'type' | 'working' | 'done';

/**
 * "Delete everything", in two steps (README: the row exists, and it must not be one tap).
 * First what will go and what will not; then the phrase typed out. The core checks the phrase
 * again (`api_delete_everything`), so a button that is enabled by mistake still deletes nothing.
 * It works session by session and reports `wipe-progress`; when it is over it says what was
 * deleted, what was kept on legal hold and which folders could not be emptied.
 */
export function DeleteEverythingDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [step, setStep] = useState<Step>('ask');
  const [typed, setTyped] = useState('');
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [report, setReport] = useState<WipeReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const deviceWord = deviceWordNow();

  useEffect(() => {
    if (!open) return;
    setStep('ask');
    setTyped('');
    setProgress(null);
    setReport(null);
    setError(null);
  }, [open]);

  useEffect(() => privacyService.onWipeProgress(setProgress), []);

  const run = async () => {
    if (!phraseMatches(typed)) return;
    setStep('working');
    setError(null);
    try {
      setReport(await privacyService.deleteEverything(typed));
      setStep('done');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setStep('type');
    }
  };

  // The dialog cannot be dismissed while it is deleting.
  const change = (next: boolean) => {
    if (step === 'working') return;
    onOpenChange(next);
    // The list of meetings the app holds in memory is now wrong: start it afresh.
    if (!next && step === 'done') window.location.reload();
  };

  return (
    <SettingsDialog
      open={open}
      onOpenChange={change}
      title={step === 'done' ? 'Deleted.' : 'Delete everything?'}
      description={
        step === 'ask'
          ? deleteEverythingBody(deviceWord)
          : step === 'type'
            ? `To go on, type ${DELETE_EVERYTHING_PHRASE} below.`
            : step === 'working'
              ? 'Deleting. Keep Skjald open until it is done.'
              : report
                ? wipeSummary(report)
                : undefined
      }
    >
      {step === 'ask' && (
        <div className="flex justify-end gap-2.5">
          <RowButton onClick={() => onOpenChange(false)}>Keep</RowButton>
          <RowButton variant="destructive" onClick={() => setStep('type')}>
            Continue
          </RowButton>
        </div>
      )}

      {step === 'type' && (
        <>
          <input
            type="text"
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') void run();
            }}
            placeholder={DELETE_EVERYTHING_PHRASE}
            aria-label={`Type ${DELETE_EVERYTHING_PHRASE} to confirm`}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            autoFocus
            className="mb-4 min-h-11 py-2 w-full rounded-field border-[0.5px] border-glass-edge bg-glass px-3.5 text-[1rem] text-fg placeholder:text-dim focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          />
          {error && (
            <p role="alert" className="mb-3 text-[0.8125rem] text-pink">
              {error}
            </p>
          )}
          <div className="flex justify-end gap-2.5">
            <RowButton onClick={() => onOpenChange(false)}>Keep</RowButton>
            <RowButton variant="destructive" disabled={!phraseMatches(typed)} onClick={() => void run()}>
              Delete everything
            </RowButton>
          </div>
        </>
      )}

      {step === 'working' && (
        <div
          role="progressbar"
          aria-label="Deleting"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round((progress ? progressFraction(progress.done, progress.total) : 0) * 100)}
        >
          <div className="h-1.5 overflow-hidden rounded-full bg-track">
            <div
              className="h-full rounded-full bg-pink transition-[width]"
              style={{ width: `${(progress ? progressFraction(progress.done, progress.total) : 0) * 100}%` }}
            />
          </div>
          <div className="mt-2 font-mono text-eyebrow uppercase text-dim">
            {progress ? progressLine(progress.done, progress.total) : 'Starting'}
          </div>
        </div>
      )}

      {step === 'done' && (
        <div className="flex justify-end">
          <RowButton onClick={() => change(false)}>Done</RowButton>
        </div>
      )}
    </SettingsDialog>
  );
}
