import type { Platform } from '@/hooks/usePlatform';

/**
 * How dictation shortcuts are written and read. The core stores the hold and hands-free
 * shortcuts as sets of key tokens ("Fn", "Control", "Space") captured natively, and the
 * fallback shortcut as an accelerator string ("Alt+Space") captured in the webview.
 */

// Modifiers first, in the order the system writes them, then the key.
const KEY_ORDER = ['Control', 'Alt', 'Shift', 'Super', 'Fn'];
const MAC_SYMBOLS: Record<string, string> = { Control: '⌃', Alt: '⌥', Shift: '⇧', Super: '⌘', Fn: 'Fn' };
const OTHER_NAMES: Record<string, string> = { Control: 'Ctrl', Alt: 'Alt', Shift: 'Shift', Super: 'Win', Fn: 'Fn' };

/** "⌥ Space" on a Mac, "Alt + Space" elsewhere; an empty chord is a dash. */
export function shortcutLabel(keys: readonly string[], platform: Platform): string {
  if (keys.length === 0) return '—';
  const rank = (key: string) => {
    const at = KEY_ORDER.indexOf(key);
    return at === -1 ? KEY_ORDER.length : at;
  };
  const mac = platform === 'macos';
  const names = mac ? MAC_SYMBOLS : OTHER_NAMES;
  return [...keys]
    .sort((a, b) => rank(a) - rank(b))
    .map((key) => names[key] ?? key)
    .join(mac ? ' ' : ' + ');
}

/** "Hold ⌥ Space" (prototype `recording`, Dictation > Shortcut). */
export function holdShortcutLabel(keys: readonly string[], platform: Platform): string {
  return keys.length === 0 ? '—' : `Hold ${shortcutLabel(keys, platform)}`;
}

/** The fallback shortcut is stored as an accelerator, "Alt+Space". */
export function acceleratorLabel(accelerator: string, platform: Platform): string {
  return shortcutLabel(accelerator.split('+').filter(Boolean), platform);
}

const NAMED_KEYS: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  Escape: 'Escape',
  Tab: 'Tab',
  Backspace: 'Backspace',
  Delete: 'Delete',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Comma: ',',
  Period: '.',
  Slash: '/',
  Semicolon: ';',
  Quote: "'",
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Minus: '-',
  Equal: '=',
  Backquote: '`',
};

function keyToken(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  return NAMED_KEYS[code] ?? null;
}

/**
 * The accelerator for a key press, or null when it is not one: a modifier (Control, Alt,
 * Shift or Super) and a key are both needed. Fn and the Windows key alone never reach the
 * webview as keys, which is why the hold and hands-free shortcuts are captured natively and
 * only the fallback goes through this.
 */
export function acceleratorFromKeyEvent(
  event: Pick<KeyboardEvent, 'code' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>,
): string | null {
  const modifiers: string[] = [];
  if (event.ctrlKey) modifiers.push('Control');
  if (event.altKey) modifiers.push('Alt');
  if (event.shiftKey) modifiers.push('Shift');
  if (event.metaKey) modifiers.push('Super');
  const key = keyToken(event.code);
  if (!key || modifiers.length === 0) return null;
  return [...modifiers, key].join('+');
}
