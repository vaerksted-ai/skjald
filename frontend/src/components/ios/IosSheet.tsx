'use client';

import React, { useEffect } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { DIALOG_CARD, usePresentation } from './presentation';

/** `sheetUp` 320 ms cubic-bezier(.2,.8,.2,1); scrim `fade` 200 ms (design handoff). */
const SHEET_EASE = [0.2, 0.8, 0.2, 1] as const;
/** Dragging the sheet down this far (px) dismisses it. */
const DISMISS_DRAG = 80;

interface IosSheetProps {
  open: boolean;
  onClose: () => void;
  /** Accessible name for the dialog. */
  label: string;
  /** Card width when presented as a dialog (iPad/Mac), px. */
  width?: number;
  children: React.ReactNode;
}

/**
 * iPhone bottom sheet: glass panel, 34 px top radius, grabber, scrim. Escape,
 * a scrim tap or a downward drag closes it. Motion respects Reduce Motion via
 * the shell's MotionConfig. Under the iPad/Mac shell it is a centred card.
 */
export function IosSheet({ open, onClose, label, width = 460, children }: IosSheetProps) {
  const presentation = usePresentation();
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (presentation === 'dialog') {
    return (
      <AnimatePresence>
        {open && (
          <div className="absolute inset-0 z-[60] flex items-center justify-center">
            <motion.button
              type="button"
              aria-label="Dismiss"
              onClick={onClose}
              className="absolute inset-0 cursor-default bg-ink/[0.28]"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.2 }}
            />
            <motion.div
              role="dialog"
              aria-modal="true"
              aria-label={label}
              className={DIALOG_CARD}
              style={{ width }}
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 8 }}
              transition={{ duration: 0.26, ease: SHEET_EASE }}
            >
              {children}
            </motion.div>
          </div>
        )}
      </AnimatePresence>
    );
  }

  return (
    <AnimatePresence>
      {open && (
        <div className="absolute inset-0 z-50 flex flex-col justify-end">
          <motion.button
            type="button"
            aria-label="Dismiss"
            onClick={onClose}
            className="absolute inset-0 cursor-default bg-scrim"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.2 }}
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={label}
            className="relative rounded-t-sheet bg-glass-sheet px-5 pt-3 shadow-sheet backdrop-blur-[40px] backdrop-saturate-[1.8]"
            style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)' }}
            initial={{ y: '100%' }}
            animate={{ y: 0 }}
            exit={{ y: '100%' }}
            transition={{ duration: 0.32, ease: SHEET_EASE }}
            drag="y"
            dragConstraints={{ top: 0, bottom: 0 }}
            dragElastic={{ top: 0, bottom: 0.6 }}
            onDragEnd={(_, info) => {
              if (info.offset.y > DISMISS_DRAG) onClose();
            }}
          >
            <div aria-hidden className="mx-auto mb-[18px] h-1 w-[38px] rounded-full bg-ink/[0.18]" />
            {children}
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
