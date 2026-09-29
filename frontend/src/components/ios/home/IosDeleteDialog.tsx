'use client';

import React, { useEffect } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { deviceWordNow } from '@/hooks/usePlatform';

interface IosDeleteDialogProps {
  /** Title of the session being deleted; null when closed. */
  title: string | null;
  /** Override for other confirmations (defaults to the session delete copy). */
  heading?: string;
  body?: string;
  /** The destructive button's label (default "Delete"). */
  confirmLabel?: string;
  onKeep: () => void;
  onDelete: () => void;
}

/**
 * Delete always confirms (design handoff "Interactions"). Drawn, as in the
 * prototype, as a centred card rising over the scrim.
 */
export function IosDeleteDialog({ title, heading, body, confirmLabel = 'Delete', onKeep, onDelete }: IosDeleteDialogProps) {
  const open = title !== null;

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onKeep();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onKeep]);

  return (
    <AnimatePresence>
      {open && (
        <div className="absolute inset-0 z-50 flex items-center justify-center px-6">
          <motion.button
            type="button"
            aria-label="Keep"
            onClick={onKeep}
            className="absolute inset-0 cursor-default bg-scrim"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.2 }}
          />
          <motion.div
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="ios-delete-title"
            aria-describedby="ios-delete-body"
            className="relative w-full max-w-[400px] rounded-[22px] border-[0.5px] border-ink/[0.18] bg-surface/[0.94] px-5 pb-[18px] pt-[22px] shadow-[0_24px_60px_rgba(17,17,16,0.28),inset_0_1px_0_rgba(255,255,255,0.9)] backdrop-blur-[40px] backdrop-saturate-[1.8]"
            initial={{ opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 12 }}
            transition={{ duration: 0.22, ease: 'easeOut' }}
          >
            <h2 id="ios-delete-title" className="text-[20px] font-bold leading-[1.2] tracking-[-0.025em] text-ink">
              {heading ?? `Delete “${title}”?`}
            </h2>
            <p id="ios-delete-body" className="mt-2.5 text-[14.5px] leading-normal text-ink-secondary">
              {body ??
                `Recording, transcript, outcome and notes are removed from this ${deviceWordNow()}. Anything already sent stays where it went.`}
            </p>
            <div className="mt-5 flex gap-2.5">
              <button
                type="button"
                onClick={onKeep}
                autoFocus
                className="min-h-11 flex-1 rounded-[13px] border-[1.5px] border-hairline p-[13px] text-[15px] font-semibold text-ink transition-colors active:border-ink-muted active:bg-surface-raised"
              >
                Keep
              </button>
              <button
                type="button"
                onClick={onDelete}
                className="min-h-11 flex-1 rounded-[13px] bg-record p-[13px] text-[15px] font-semibold text-[#FAFAF8] transition-opacity active:opacity-90"
              >
                {confirmLabel}
              </button>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
