'use client';

import { RowButton } from './rows';
import { SettingsDialog } from './rows/SettingsDialog';

/**
 * "Are you sure?" for an action a Settings row cannot undo (disconnect, remove, regenerate).
 * In-app rather than `window.confirm`, which WKWebView answers with false at once.
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  body,
  confirmLabel,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  body: string;
  confirmLabel: string;
  onConfirm: () => void;
}) {
  return (
    <SettingsDialog open={open} onOpenChange={onOpenChange} title={title} description={body}>
      <div className="flex justify-end gap-2.5">
        <RowButton onClick={() => onOpenChange(false)}>Keep</RowButton>
        <RowButton
          variant="destructive"
          onClick={() => {
            onOpenChange(false);
            onConfirm();
          }}
        >
          {confirmLabel}
        </RowButton>
      </div>
    </SettingsDialog>
  );
}
