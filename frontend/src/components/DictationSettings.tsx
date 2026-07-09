import React, { useEffect, useState, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';

const DEFAULT_SHORTCUT = 'Alt+Space';

// Maps a JS KeyboardEvent to a tauri-plugin-global-shortcut accelerator token.
// Reference: the underlying `global-hotkey` crate's parser accepts bare letters/digits
// ("A", "1"), short arrow names ("Up"/"Down"/"Left"/"Right"), and named keys
// ("Space", "Enter", "Escape", ...) - see its `parse_key` match arms.
function mapKeyToken(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;

  const named: Record<string, string> = {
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
  return named[code] ?? null;
}

// Requires at least one modifier so we never bind a bare key (e.g. plain "A") as a
// system-wide shortcut, which would swallow that key everywhere.
function eventToAccelerator(e: KeyboardEvent): string | null {
  const modifiers: string[] = [];
  if (e.ctrlKey) modifiers.push('Control');
  if (e.altKey) modifiers.push('Alt');
  if (e.shiftKey) modifiers.push('Shift');
  if (e.metaKey) modifiers.push('Super');

  const key = mapKeyToken(e.code);
  if (!key || modifiers.length === 0) return null;

  return [...modifiers, key].join('+');
}

function formatShortcut(shortcut: string): string {
  return shortcut.split('+').join(' + ');
}

export function DictationSettings() {
  const [shortcut, setShortcut] = useState(DEFAULT_SHORTCUT);
  const [loading, setLoading] = useState(true);
  const [capturing, setCapturing] = useState(false);
  const [saving, setSaving] = useState(false);
  const captureRef = useRef(false);

  useEffect(() => {
    invoke<string>('get_dictation_shortcut')
      .then(setShortcut)
      .catch((error) => {
        console.error('Failed to load dictation shortcut:', error);
      })
      .finally(() => setLoading(false));
  }, []);

  const saveShortcut = useCallback(async (next: string) => {
    setSaving(true);
    try {
      await invoke('set_dictation_shortcut', { shortcut: next });
      setShortcut(next);
      toast.success('Dictation shortcut updated', {
        description: formatShortcut(next),
      });
    } catch (error) {
      console.error('Failed to save dictation shortcut:', error);
      toast.error('Failed to save dictation shortcut', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSaving(false);
    }
  }, []);

  useEffect(() => {
    if (!capturing) return;
    captureRef.current = true;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (!captureRef.current) return;
      e.preventDefault();

      if (e.code === 'Escape') {
        setCapturing(false);
        return;
      }

      const accelerator = eventToAccelerator(e);
      if (!accelerator) return; // still waiting for a non-modifier key

      captureRef.current = false;
      setCapturing(false);
      saveShortcut(accelerator);
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      captureRef.current = false;
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [capturing, saveShortcut]);

  if (loading) {
    return (
      <div className="animate-pulse">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Dictation</h3>
        <p className="text-sm text-gray-600 mb-6">
          Hold the shortcut below to dictate. Speak while holding it, then release - the
          transcribed text is pasted at your cursor in whichever app is focused.
        </p>
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Push-to-talk shortcut</div>
          <div className="text-sm text-gray-600">
            {capturing
              ? 'Press a key combination (Esc to cancel)...'
              : 'Hold this combination anywhere to dictate'}
          </div>
        </div>
        <button
          onClick={() => setCapturing(true)}
          disabled={saving || capturing}
          className="px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors font-mono min-w-[140px] text-center disabled:opacity-50"
        >
          {capturing ? 'Listening...' : formatShortcut(shortcut)}
        </button>
      </div>

      <div className="p-4 border rounded-lg bg-blue-50">
        <div className="text-sm text-blue-800">
          Dictation reuses whichever Whisper model is currently selected under the
          Transcription tab - no separate model to configure here.
        </div>
      </div>
    </div>
  );
}
