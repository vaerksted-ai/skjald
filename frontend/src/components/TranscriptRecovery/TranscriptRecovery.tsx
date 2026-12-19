/**
 * TranscriptRecovery
 *
 * The "Your recording was recovered" card (design handoff v5.1, Recovery › Crash): shown when
 * a recording was cut short and its chunks are still on disk. One next step, Write it up, and
 * Discard. With several, the card handles the oldest and says how many more wait.
 */

import React, { useState } from 'react';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog';
import { MeetingMetadata, StoredTranscript } from '@/services/indexedDBService';
import { confirmAction } from '@/lib/confirmAction';

interface TranscriptRecoveryProps {
  isOpen: boolean;
  onClose: () => void;
  recoverableMeetings: MeetingMetadata[];
  onRecover: (meetingId: string) => Promise<any>;
  onDelete: (meetingId: string) => Promise<void>;
  /** Kept for callers; the card no longer previews lines. */
  onLoadPreview?: (meetingId: string) => Promise<StoredTranscript[]>;
}

/** Whole minutes that were saved, at least 1. */
function savedMinutes(meeting: MeetingMetadata): number {
  return Math.max(1, Math.round((meeting.lastUpdated - meeting.startTime) / 60000));
}

export function TranscriptRecovery({ isOpen, onClose, recoverableMeetings, onRecover, onDelete }: TranscriptRecoveryProps) {
  const [busy, setBusy] = useState<'write' | 'discard' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const meeting = recoverableMeetings[0];
  if (!meeting) return null;
  const more = recoverableMeetings.length - 1;

  const writeItUp = async () => {
    setBusy('write');
    setError(null);
    try {
      await onRecover(meeting.meetingId);
      if (more === 0) onClose();
    } catch (e) {
      console.error('Recovery failed:', e);
      setError('That did not work. Your recording is still here; try again.');
    } finally {
      setBusy(null);
    }
  };

  const discard = async () => {
    if (!(await confirmAction('Discard this recording? This cannot be undone.', { okLabel: 'Discard' }))) return;
    setBusy('discard');
    setError(null);
    try {
      await onDelete(meeting.meetingId);
      if (more === 0) onClose();
    } catch (e) {
      console.error('Discard failed:', e);
      setError('Could not discard it. Try again.');
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog open={isOpen} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="glass-sheet max-w-[400px] gap-0 rounded-[22px] border-border p-6">
        <div className="font-mono text-eyebrow uppercase text-signal">Recovered</div>
        <DialogTitle className="mt-3 text-[1.375rem] font-bold tracking-[-0.02em] text-fg">
          Your recording was recovered
        </DialogTitle>
        <DialogDescription className="mt-2 text-[0.9375rem] leading-[1.5] text-muted">
          {`Skjald closed unexpectedly during ${meeting.title}. The first ${savedMinutes(meeting)} minutes were saved.`}
          {more > 0 && ` ${more} more ${more === 1 ? 'is' : 'are'} waiting.`}
        </DialogDescription>
        {error && <p className="mt-3 text-[0.875rem] text-signal">{error}</p>}
        <div className="mt-5 flex gap-2.5">
          <button
            type="button"
            onClick={writeItUp}
            disabled={busy !== null}
            className="press h-11 flex-1 rounded-full bg-sunset-deep text-[0.875rem] font-semibold text-on-sunset disabled:opacity-50"
          >
            {busy === 'write' ? 'Writing it up…' : 'Write it up'}
          </button>
          <button
            type="button"
            onClick={discard}
            disabled={busy !== null}
            className="press h-11 flex-1 rounded-full border border-border text-[0.875rem] font-semibold text-fg disabled:opacity-50"
          >
            Discard
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
