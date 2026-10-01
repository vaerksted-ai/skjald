import { invoke } from '@tauri-apps/api/core';

/**
 * A native OK/Cancel confirmation. `window.confirm()` cannot be used: wry's
 * WKWebView UI delegate implements no JavaScript confirm panel, so on macOS
 * and iOS it returns false at once and the guarded action never runs. This
 * goes through tauri-plugin-dialog's `message` command instead (the JS package
 * is not installed; the command is called directly).
 *
 * Outside Tauri (the Next dev server in a browser) it falls back to confirm().
 */
export async function confirmAction(
  message: string,
  { title, okLabel = 'OK', cancelLabel = 'Cancel' }: { title?: string; okLabel?: string; cancelLabel?: string } = {},
): Promise<boolean> {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    return window.confirm(message);
  }
  const result = await invoke<string>('plugin:dialog|message', {
    title: title ?? null,
    message,
    kind: 'warning',
    buttons: { OkCancelCustom: [okLabel, cancelLabel] },
  });
  // Custom buttons answer with the pressed button's label (desktop); iOS answers Ok/Cancel.
  return result === okLabel || result === 'Ok' || result === 'Yes';
}
