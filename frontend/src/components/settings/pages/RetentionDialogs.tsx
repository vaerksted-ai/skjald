'use client';

import { format } from 'date-fns';
import { AlertDialog, Dialog } from 'radix-ui';
import type { TimelineSession } from '@/lib/timeline';

/**
 * The two dialogs Privacy & data opens, drawn as the v4 dialogs are: a centred 22 px glass card
 * over the scrim (Reduce Transparency swaps the glass for paper through `--glass-sheet`). The
 * overlay centres the card, so the card's rise animation does not fight a centring transform.
 */

const SCRIM = 'fixed inset-0 z-50 grid place-items-center bg-scrim px-6 data-[state=open]:animate-fade';
const CARD =
  'glass relative w-full max-w-[400px] rounded-[22px] bg-glass-sheet px-5 pb-[18px] pt-[22px] text-ink outline-none data-[state=open]:animate-rise';
const TITLE = 'text-[1.25rem] font-bold leading-[1.2] tracking-[-0.025em] text-ink';
const BODY = 'mt-2.5 text-[0.9062rem] leading-normal text-ink-secondary';
const BUTTON =
  'press min-h-11 flex-1 rounded-[13px] p-[13px] text-[0.9375rem] font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background';
const OUTLINE_BUTTON = `${BUTTON} border-[1.5px] border-hairline text-ink hover:border-ink-muted`;

/**
 * A destructive question that must be answered: Keep (the default, focused) or the destructive
 * button. Used for a shorter schedule (with how much goes) and for Free up.
 */
export function ConfirmDialog({
  open,
  heading,
  body,
  confirmLabel = 'Delete',
  onKeep,
  onConfirm,
}: {
  open: boolean;
  heading: string;
  body: string;
  confirmLabel?: string;
  onKeep: () => void;
  onConfirm: () => void;
}) {
  return (
    <AlertDialog.Root open={open} onOpenChange={(next) => !next && onKeep()}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className={SCRIM}>
          <AlertDialog.Content className={CARD}>
            <AlertDialog.Title className={TITLE}>{heading}</AlertDialog.Title>
            <AlertDialog.Description className={BODY}>{body}</AlertDialog.Description>
            <div className="mt-5 flex gap-2.5">
              <AlertDialog.Cancel className={OUTLINE_BUTTON}>Keep</AlertDialog.Cancel>
              <AlertDialog.Action onClick={onConfirm} className={`${BUTTON} bg-signal text-paper hover:bg-signal/90`}>
                {confirmLabel}
              </AlertDialog.Action>
            </div>
          </AlertDialog.Content>
        </AlertDialog.Overlay>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

/** Pick a session to put on hold, from the sessions that are not already listed. */
export function HoldPickerDialog({
  open,
  sessions,
  onHold,
  onClose,
}: {
  open: boolean;
  sessions: readonly TimelineSession[];
  onHold: (id: string) => void;
  onClose: () => void;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && onClose()}>
      <Dialog.Portal>
        <Dialog.Overlay className={SCRIM}>
          <Dialog.Content className={`${CARD} flex max-h-[min(560px,calc(100vh-96px))] flex-col`}>
            <Dialog.Title className={TITLE}>Hold a session</Dialog.Title>
            <Dialog.Description className={BODY}>The schedule will never delete a session on hold.</Dialog.Description>
            <div className="-mx-2 mt-3 min-h-0 flex-1 overflow-y-auto">
              <ul className="divide-y divide-ink/10">
                {sessions.map((s) => (
                  <li key={s.id}>
                    <button
                      type="button"
                      onClick={() => onHold(s.id)}
                      className="flex min-h-11 w-full flex-col items-start rounded-[10px] px-2 py-2.5 text-left transition-colors hover:bg-lift/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <span className="w-full truncate text-[0.9062rem] font-semibold text-ink">{s.title}</span>
                      <span className="mt-0.5 font-mono text-meta uppercase text-ink-muted">
                        {format(new Date(s.startedAt), 'd MMMM yyyy')}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </div>
            <div className="mt-4 flex">
              <Dialog.Close className={OUTLINE_BUTTON}>Cancel</Dialog.Close>
            </div>
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
