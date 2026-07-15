import React, { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { AlertTriangle, RefreshCw } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Switch } from '@/components/ui/switch';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { useIsLinux, usePlatform } from '@/hooks/usePlatform';
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection';

interface AppPreferences {
  launch_at_startup: boolean;
  always_show_hud: boolean;
  show_in_dock: boolean;
  auto_add_to_dictionary: boolean;
}

type CaptureTarget = 'hold' | 'handsfree';

interface KeyChord {
  keys: string[];
}

interface DictationPreferences {
  hold_shortcut: KeyChord;
  handsfree_shortcut: KeyChord;
  fallback_shortcut: string;
  migrated_from_legacy: string | null;
  default_language: string;
  quick_select_languages: string[];
}

type Backend = 'native' | 'fallback';
type PermissionStatus = 'granted' | 'denied' | 'not_determined' | 'not_applicable';

interface BackendStatus {
  backend: Backend;
  permission: PermissionStatus;
}

interface CaptureUpdatePayload {
  keys: string[];
  finalized: boolean;
}

function formatChord(chord: KeyChord | string[]): string {
  const keys = Array.isArray(chord) ? chord : chord.keys;
  return keys.length ? keys.join(' + ') : '—';
}

// English and Danish are pinned to the top of the dictation language dropdowns (ahead of
// alphabetical order) since they're this app's most common languages.
const PRIORITY_LANGUAGE_CODES = ['en', 'da'];

function sortLanguagesAlphabetically<T extends { code: string; name: string }>(languages: T[]): T[] {
  return [...languages].sort((a, b) => {
    const aIndex = PRIORITY_LANGUAGE_CODES.indexOf(a.code);
    const bIndex = PRIORITY_LANGUAGE_CODES.indexOf(b.code);
    if (aIndex !== -1 && bIndex !== -1) return aIndex - bIndex;
    if (aIndex !== -1) return -1;
    if (bIndex !== -1) return 1;
    return a.name.localeCompare(b.name);
  });
}

// ---- Legacy accelerator capture, kept only for the degraded-mode fallback shortcut. ----
// Fn/Win-as-trigger never reach browser KeyboardEvents, so this can't drive the hold/
// hands-free rows above - those are captured natively instead (see startCapture below).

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

export function DictationSettings() {
  const router = useRouter();
  const isLinux = useIsLinux();
  const platform = usePlatform();
  const isMacOS = platform === 'macos';

  const [loading, setLoading] = useState(true);
  const [prefs, setPrefs] = useState<DictationPreferences | null>(null);
  const [status, setStatus] = useState<BackendStatus | null>(null);
  const [rechecking, setRechecking] = useState(false);
  const [migrationDismissed, setMigrationDismissed] = useState(false);

  const [capturingTarget, setCapturingTarget] = useState<CaptureTarget | null>(null);
  const [liveKeys, setLiveKeys] = useState<string[]>([]);
  const capturingRef = useRef<CaptureTarget | null>(null);

  const [fallbackCapturing, setFallbackCapturing] = useState(false);
  const [fallbackSaving, setFallbackSaving] = useState(false);
  const [fallbackHint, setFallbackHint] = useState<string | null>(null);
  const fallbackCaptureRef = useRef(false);

  const [appPrefs, setAppPrefs] = useState<AppPreferences | null>(null);
  const [addLanguageValue, setAddLanguageValue] = useState('');

  const refresh = useCallback(async () => {
    const [nextPrefs, nextStatus] = await Promise.all([
      invoke<DictationPreferences>('get_dictation_preferences'),
      invoke<BackendStatus>('get_dictation_backend_status'),
    ]);
    setPrefs(nextPrefs);
    setStatus(nextStatus);
  }, []);

  useEffect(() => {
    refresh()
      .catch((error) => console.error('Failed to load dictation preferences:', error))
      .finally(() => setLoading(false));
  }, [refresh]);

  useEffect(() => {
    invoke<AppPreferences>('get_app_preferences')
      .then(setAppPrefs)
      .catch((error) => console.error('Failed to load app preferences:', error));
  }, []);

  const updateAppPreference = useCallback(
    async (patch: Partial<AppPreferences>) => {
      if (!appPrefs) return;
      const previous = appPrefs;
      const next = { ...appPrefs, ...patch };
      setAppPrefs(next);
      try {
        await invoke('set_app_preferences', { preferences: next });
      } catch (error) {
        console.error('Failed to update app preferences:', error);
        setAppPrefs(previous);
      }
    },
    [appPrefs]
  );

  const handleAlwaysShowHudChange = useCallback(
    async (checked: boolean) => {
      if (!appPrefs) return;
      const previous = appPrefs;
      setAppPrefs({ ...appPrefs, always_show_hud: checked });
      try {
        await invoke('set_always_show_hud', { alwaysShow: checked });
      } catch (error) {
        console.error('Failed to update always-show-hud setting:', error);
        setAppPrefs(previous);
      }
    },
    [appPrefs]
  );

  const updateDictationLanguages = useCallback(
    async (patch: Partial<Pick<DictationPreferences, 'default_language' | 'quick_select_languages'>>) => {
      if (!prefs) return;
      const previous = prefs;
      setPrefs({ ...prefs, ...patch });
      try {
        if (patch.default_language !== undefined) {
          await invoke('set_dictation_default_language', { language: patch.default_language });
        }
        if (patch.quick_select_languages !== undefined) {
          await invoke('set_dictation_quick_select_languages', { languages: patch.quick_select_languages });
        }
      } catch (error) {
        console.error('Failed to update dictation language preferences:', error);
        setPrefs(previous);
      }
    },
    [prefs]
  );

  const cancelCapture = useCallback((reason: string) => {
    if (!capturingRef.current) return;
    capturingRef.current = null;
    setCapturingTarget(null);
    setLiveKeys([]);
    invoke('cancel_shortcut_capture', { reason }).catch(() => {});
  }, []);

  // Cancel any in-progress native capture if the settings screen is left mid-capture.
  useEffect(() => () => cancelCapture('unmount'), [cancelCapture]);

  const startCapture = useCallback(async (target: CaptureTarget) => {
    if (capturingRef.current) return;
    capturingRef.current = target;
    setCapturingTarget(target);
    setLiveKeys([]);
    try {
      await invoke('start_shortcut_capture', { target });
    } catch (error) {
      capturingRef.current = null;
      setCapturingTarget(null);
      toast.error('Could not start capture', {
        description: error instanceof Error ? error.message : String(error),
      });
    }
  }, []);

  useEffect(() => {
    if (!capturingTarget) return;

    const unlistenPromise = listen<CaptureUpdatePayload>('dictation-capture-update', (event) => {
      const target = capturingRef.current;
      if (!target) return;
      setLiveKeys(event.payload.keys);
      if (!event.payload.finalized) return;

      capturingRef.current = null;
      setCapturingTarget(null);
      invoke<KeyChord>('commit_shortcut_capture', { target })
        .then((chord) => {
          toast.success('Shortcut updated', { description: formatChord(chord) });
          return refresh();
        })
        .catch((error) => {
          toast.error('Could not save shortcut', {
            description: error instanceof Error ? error.message : String(error),
          });
        });
    });

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.code === 'Escape') {
        e.preventDefault();
        cancelCapture('escape');
      }
    };
    window.addEventListener('keydown', handleKeyDown, true);

    return () => {
      window.removeEventListener('keydown', handleKeyDown, true);
      unlistenPromise.then((fn) => fn());
    };
  }, [capturingTarget, cancelCapture, refresh]);

  const saveFallbackShortcut = useCallback(
    async (next: string) => {
      setFallbackSaving(true);
      try {
        await invoke('set_dictation_fallback_shortcut', { shortcut: next });
        toast.success('Fallback shortcut updated', { description: next.split('+').join(' + ') });
        await refresh();
      } catch (error) {
        toast.error('Failed to save fallback shortcut', {
          description: error instanceof Error ? error.message : String(error),
        });
      } finally {
        setFallbackSaving(false);
      }
    },
    [refresh]
  );

  useEffect(() => {
    if (!fallbackCapturing) return;
    fallbackCaptureRef.current = true;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (!fallbackCaptureRef.current) return;
      e.preventDefault();

      if (e.code === 'Escape') {
        setFallbackCapturing(false);
        setFallbackHint(null);
        return;
      }

      const accelerator = eventToAccelerator(e);
      if (!accelerator) {
        // Give visible feedback instead of silently ignoring the keypress - this is a
        // browser-level accelerator capture, so Win/Cmd can never work as its trigger key
        // (it never resolves to a KeyboardEvent.code the way it does for the natively
        // captured hold/hands-free chords above).
        setFallbackHint(
          e.key === 'Meta'
            ? "The Windows key can't be used here - hold Ctrl, Alt, or Shift and press another key"
            : 'Hold a modifier (Ctrl, Alt, or Shift) and press another key'
        );
        return;
      }

      fallbackCaptureRef.current = false;
      setFallbackCapturing(false);
      setFallbackHint(null);
      saveFallbackShortcut(accelerator);
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      fallbackCaptureRef.current = false;
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [fallbackCapturing, saveFallbackShortcut]);

  const openInputMonitoringSettings = async () => {
    try {
      await invoke('open_system_settings', { preferencePane: 'Privacy_ListenEvent' });
    } catch (error) {
      console.error('Failed to open Input Monitoring settings:', error);
    }
  };

  const recheckBackend = async () => {
    setRechecking(true);
    try {
      const next = await invoke<BackendStatus>('retry_native_dictation_backend');
      setStatus(next);
      if (next.backend === 'native') {
        toast.success('Native dictation shortcuts are active');
        await refresh();
      }
    } catch (error) {
      console.error('Failed to recheck dictation backend:', error);
    } finally {
      setRechecking(false);
    }
  };

  if (loading || !prefs || !status) {
    return (
      <div className="animate-pulse">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const isFallback = status.backend === 'fallback';

  const selectableLanguages = sortLanguagesAlphabetically(
    WHISPER_LANGUAGES.filter((lang) => lang.code !== 'auto' && lang.code !== 'auto-translate')
  );
  const addableLanguages = selectableLanguages.filter(
    (lang) => lang.code !== prefs.default_language && !prefs.quick_select_languages.includes(lang.code)
  );
  const languageName = (code: string) =>
    selectableLanguages.find((lang) => lang.code === code)?.name || code;

  return (
    <div className="space-y-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Dictation</h3>
        <p className="text-sm text-gray-600 mb-6">
          Hold the shortcut below to dictate. While holding it, press Space to switch to
          hands-free listening so you can take your hands off the keyboard - press the
          shortcut again to stop. Speak, then stop - the transcribed text is pasted at your
          cursor in whichever app is focused.
        </p>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="font-medium mb-1">Dictation language</div>
        <p className="text-sm text-gray-600 mb-4">
          The language dictation starts with, plus any quick-select languages you can
          switch to from the dictation bar&apos;s globe icon. Auto-detect is always
          available there regardless of this list.
        </p>

        <div className="mb-4">
          <label
            htmlFor="dictation-default-language"
            className="block text-xs font-medium text-gray-500 mb-1"
          >
            Default language
          </label>
          <Select
            value={prefs.default_language}
            onValueChange={(value) => updateDictationLanguages({ default_language: value })}
          >
            <SelectTrigger id="dictation-default-language" className="w-full max-w-xs">
              <SelectValue />
            </SelectTrigger>
            <SelectContent className="max-h-64 overflow-y-auto">
              {selectableLanguages.map((lang) => (
                <SelectItem key={lang.code} value={lang.code}>
                  {lang.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        <div>
          <div className="text-xs font-medium text-gray-500 mb-1">Quick-select languages</div>
          <div className="flex flex-wrap items-center gap-2 mb-2">
            {prefs.quick_select_languages.length === 0 && (
              <span className="text-sm text-gray-400">None added yet</span>
            )}
            {prefs.quick_select_languages.map((code) => (
              <span
                key={code}
                className="inline-flex items-center rounded-full border bg-gray-100 border-gray-200 text-gray-800 text-sm overflow-hidden"
              >
                <span className="pl-3 pr-1 py-1">{languageName(code)}</span>
                <button
                  type="button"
                  aria-label={`Remove ${languageName(code)}`}
                  onClick={() =>
                    updateDictationLanguages({
                      quick_select_languages: prefs.quick_select_languages.filter((c) => c !== code),
                    })
                  }
                  className="pr-2.5 pl-0.5 py-1 leading-none text-gray-400 hover:text-gray-700"
                >
                  ×
                </button>
              </span>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <Select
              value={addLanguageValue || undefined}
              onValueChange={(value) => setAddLanguageValue(value)}
              disabled={addableLanguages.length === 0}
            >
              <SelectTrigger className="w-48">
                <SelectValue placeholder="Add a language…" />
              </SelectTrigger>
              <SelectContent className="max-h-64 overflow-y-auto">
                {addableLanguages.map((lang) => (
                  <SelectItem key={lang.code} value={lang.code}>
                    {lang.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <button
              type="button"
              disabled={!addLanguageValue}
              onClick={() => {
                if (!addLanguageValue) return;
                updateDictationLanguages({
                  quick_select_languages: [...prefs.quick_select_languages, addLanguageValue],
                });
                setAddLanguageValue('');
              }}
              className="px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors disabled:opacity-50"
            >
              Add
            </button>
          </div>
        </div>
      </div>

      {!migrationDismissed && prefs.migrated_from_legacy && (
        <Alert className="border-blue-200 bg-blue-50">
          <AlertTitle className="text-blue-900">Your dictation shortcut moved</AlertTitle>
          <AlertDescription className="text-blue-800">
            <p className="mb-2">
              Your previous shortcut ({formatChord(prefs.migrated_from_legacy.split('+'))}) is now
              the fallback shortcut, used only when the shortcuts below can&apos;t run.
              Hold-to-dictate and hands-free now default to the combinations below.
            </p>
            <button onClick={() => setMigrationDismissed(true)} className="text-sm font-medium underline">
              Got it
            </button>
          </AlertDescription>
        </Alert>
      )}

      {isFallback && (
        <Alert variant="destructive" className="border-amber-400 bg-amber-50">
          <AlertTriangle className="h-5 w-5 text-amber-600" />
          <AlertTitle className="text-amber-900 font-semibold">
            {isLinux
              ? 'Hold / hands-free shortcuts not available on Linux'
              : isMacOS
                ? 'Input Monitoring permission required'
                : 'Dictation shortcut listener unavailable'}
          </AlertTitle>
          {!isLinux && (
            <div className="mt-4 flex flex-wrap gap-2">
              {isMacOS && (
                <button
                  onClick={openInputMonitoringSettings}
                  className="inline-flex items-center gap-2 px-4 py-2 text-sm font-medium text-white bg-amber-600 hover:bg-amber-700 rounded-md transition-colors"
                >
                  Open Input Monitoring Settings
                </button>
              )}
              <button
                onClick={recheckBackend}
                disabled={rechecking}
                className="inline-flex items-center gap-2 px-4 py-2 text-sm font-medium text-amber-900 bg-amber-100 hover:bg-amber-200 rounded-md transition-colors disabled:opacity-50"
              >
                <RefreshCw className={`h-4 w-4 ${rechecking ? 'animate-spin' : ''}`} />
                Recheck
              </button>
            </div>
          )}
          <AlertDescription className="text-amber-800 mt-2">
            {isLinux
              ? "Modifier-only hold/hands-free dictation shortcuts aren't supported on Linux yet. Configure the fallback shortcut below instead."
              : isMacOS
                ? 'Skjald needs Input Monitoring permission to detect the hold-to-dictate and hands-free shortcuts system-wide. Grant it in System Settings, then click Recheck.'
                : "The system-wide shortcut listener couldn't start, so dictation is using the fallback shortcut below instead of the hold/hands-free shortcuts."}
          </AlertDescription>
        </Alert>
      )}

      <div className={isFallback ? 'opacity-50 pointer-events-none' : ''}>
        <ShortcutRow
          label="Hold to dictate"
          description={
            capturingTarget === 'hold'
              ? 'Hold the keys, then release them to save (Esc to cancel)'
              : 'Hold this combination anywhere to dictate'
          }
          value={formatChord(prefs.hold_shortcut)}
          capturing={capturingTarget === 'hold'}
          liveLabel={capturingTarget === 'hold' ? (liveKeys.length ? formatChord(liveKeys) : 'Press keys…') : null}
          disabled={capturingTarget !== null && capturingTarget !== 'hold'}
          onChange={() => startCapture('hold')}
        />
        <ShortcutRow
          label="Hands-free"
          description={
            capturingTarget === 'handsfree'
              ? 'Hold the hold-shortcut + Space, then release to save (Esc to cancel)'
              : 'While holding the shortcut above, press Space to latch hands-free listening on'
          }
          value={formatChord(prefs.handsfree_shortcut)}
          capturing={capturingTarget === 'handsfree'}
          liveLabel={
            capturingTarget === 'handsfree' ? (liveKeys.length ? formatChord(liveKeys) : 'Press keys…') : null
          }
          disabled={capturingTarget !== null && capturingTarget !== 'handsfree'}
          onChange={() => startCapture('handsfree')}
        />
      </div>

      <div className="p-4 border rounded-lg">
        <div className="flex items-center justify-between">
          <div className="flex-1">
            <div className="font-medium">Fallback shortcut</div>
            <div className="text-sm text-gray-600">
              {fallbackCapturing
                ? (fallbackHint ?? 'Press a modifier (Ctrl, Alt, or Shift) plus another key…')
                : isFallback
                  ? 'Used now, since the shortcuts above are unavailable'
                  : "Used only if the shortcuts above can't run"}
            </div>
          </div>
          <button
            onClick={() => {
              setFallbackHint(null);
              setFallbackCapturing(true);
            }}
            disabled={fallbackSaving || fallbackCapturing}
            className="px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors font-mono min-w-[140px] text-center disabled:opacity-50"
          >
            {fallbackCapturing ? 'Listening...' : prefs.fallback_shortcut.split('+').join(' + ')}
          </button>
        </div>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="flex items-center justify-between">
          <div className="flex-1">
            <div className="font-medium">Always show the dictation bar</div>
            <div className="text-sm text-gray-600">
              Keep the dictation status bar visible even when you&apos;re not actively dictating
            </div>
          </div>
          <Switch
            checked={appPrefs?.always_show_hud ?? false}
            onCheckedChange={handleAlwaysShowHudChange}
            disabled={!appPrefs}
          />
        </div>
      </div>

      <div className="p-4 border rounded-lg">
        <div className="flex items-center justify-between">
          <div className="flex-1">
            <div className="font-medium">Automatically learn corrected words</div>
            <div className="text-sm text-gray-600">
              When you correct a dictated word, remember it to improve future transcriptions
            </div>
          </div>
          <Switch
            checked={appPrefs?.auto_add_to_dictionary ?? true}
            onCheckedChange={(checked) => updateAppPreference({ auto_add_to_dictionary: checked })}
            disabled={!appPrefs}
          />
        </div>
      </div>

      <div className="p-4 border rounded-lg bg-blue-50">
        <div className="text-sm text-blue-800">
          Dictation reuses whichever Whisper model is currently selected under the
          Transcription tab - no separate model to configure here.
        </div>
      </div>

      <div className="p-4 border rounded-lg flex items-center justify-between">
        <div>
          <div className="font-medium">Learned words</div>
          <div className="text-sm text-gray-600">
            Skjald remembers vocabulary from corrections you make after dictating.
          </div>
        </div>
        <button
          onClick={() => router.push('/dictionary')}
          className="text-sm font-medium text-blue-600 hover:text-blue-700 transition-colors whitespace-nowrap"
        >
          Manage learned words →
        </button>
      </div>
    </div>
  );
}

function ShortcutRow({
  label,
  description,
  value,
  capturing,
  liveLabel,
  disabled,
  onChange,
}: {
  label: string;
  description: string;
  value: string;
  capturing: boolean;
  liveLabel?: string | null;
  disabled: boolean;
  onChange: () => void;
}) {
  return (
    <div className="flex items-center justify-between p-4 border rounded-lg mb-3 last:mb-0">
      <div className="flex-1">
        <div className="font-medium">{label}</div>
        <div className="text-sm text-gray-600">{description}</div>
      </div>
      <button
        onClick={onChange}
        disabled={disabled}
        className="px-3 py-2 text-sm border border-gray-300 rounded-md hover:bg-gray-50 transition-colors font-mono min-w-[140px] text-center disabled:opacity-50"
      >
        {capturing ? (liveLabel ?? 'Listening...') : value}
      </button>
    </div>
  );
}
