'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { usePlatform } from '@/hooks/usePlatform';
import { acceleratorFromKeyEvent, acceleratorLabel, holdShortcutLabel, shortcutLabel } from '@/lib/dictationShortcut';
import { ButtonRow, SettingsCard, SwitchRow, ValueRow } from '../rows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

type CaptureTarget = 'hold' | 'handsfree';

interface KeyChord {
  keys: string[];
}

interface DictationPreferences {
  hold_shortcut: KeyChord;
  handsfree_shortcut: KeyChord;
  fallback_shortcut: string;
  migrated_from_legacy: string | null;
}

interface BackendStatus {
  backend: 'native' | 'fallback';
  permission: 'granted' | 'denied' | 'not_determined' | 'not_applicable';
}

interface CaptureUpdatePayload {
  keys: string[];
  finalized: boolean;
}

interface AppPreferences {
  launch_at_startup: boolean;
  always_show_hud: boolean;
  show_in_dock: boolean;
}

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Dictation on desktop (prototype `recording`, "Speak into any text field, on this <device>."),
 * as two cards.
 *
 * The first is the design's: "Shortcut", the hold-to-dictate key. Its "Type at the cursor" row
 * is not shown: dictation always pastes at the cursor and there is no setting for it. Above the
 * shortcut sit the two things that must be seen when they apply: the shortcut that moved during
 * a migration, and the missing permission (or unsupported platform) that has dictation running
 * on the fallback shortcut instead.
 *
 * The second keeps the rest of what the old Dictation page could do, out of the way: the
 * hands-free and fallback shortcuts, the dictation bar, and where the model, vocabulary and
 * languages that dictation shares are set.
 */
export function DictationCards() {
  const { device, open } = useSettingsNav();
  const platform = usePlatform();
  const mac = platform === 'macos';
  const linux = platform === 'linux';

  const [failedToLoad, setFailedToLoad] = useState(false);
  const [prefs, setPrefs] = useState<DictationPreferences | null>(null);
  const [status, setStatus] = useState<BackendStatus | null>(null);
  const [appPrefs, setAppPrefs] = useState<AppPreferences | null>(null);
  const [rechecking, setRechecking] = useState(false);
  const [migrationDismissed, setMigrationDismissed] = useState(false);

  const [capturingTarget, setCapturingTarget] = useState<CaptureTarget | null>(null);
  const [liveKeys, setLiveKeys] = useState<string[]>([]);
  const capturingRef = useRef<CaptureTarget | null>(null);

  const [fallbackCapturing, setFallbackCapturing] = useState(false);
  const [fallbackSaving, setFallbackSaving] = useState(false);
  const [fallbackHint, setFallbackHint] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const [nextPrefs, nextStatus] = await Promise.all([
      invoke<DictationPreferences>('get_dictation_preferences'),
      invoke<BackendStatus>('get_dictation_backend_status'),
    ]);
    setPrefs(nextPrefs);
    setStatus(nextStatus);
  }, []);

  useEffect(() => {
    refresh().catch((error) => {
      console.error('Failed to load dictation preferences:', error);
      setFailedToLoad(true);
    });
    invoke<AppPreferences>('get_app_preferences')
      .then(setAppPrefs)
      .catch((error) => console.error('Failed to load app preferences:', error));
  }, [refresh]);

  const changeAlwaysShowHud = async (checked: boolean) => {
    if (!appPrefs) return;
    const previous = appPrefs;
    setAppPrefs({ ...appPrefs, always_show_hud: checked });
    try {
      await invoke('set_always_show_hud', { alwaysShow: checked });
    } catch (error) {
      console.error('Failed to update always-show-hud setting:', error);
      setAppPrefs(previous);
      toast.error('Could not change the dictation bar', { description: describe(error) });
    }
  };

  const cancelCapture = useCallback((reason: string) => {
    if (!capturingRef.current) return;
    capturingRef.current = null;
    setCapturingTarget(null);
    setLiveKeys([]);
    invoke('cancel_shortcut_capture', { reason }).catch(() => {});
  }, []);

  // Leaving Settings mid-capture ends the native capture.
  useEffect(() => () => cancelCapture('unmount'), [cancelCapture]);

  const startCapture = useCallback(async (target: CaptureTarget) => {
    // Pressing a row that is already capturing restarts the capture: start_shortcut_capture
    // resets the native listener's held keys, so this is also the way out of a stuck capture.
    if (capturingRef.current) {
      await invoke('cancel_shortcut_capture', { reason: 'restart' }).catch(() => {});
    }
    capturingRef.current = target;
    setCapturingTarget(target);
    setLiveKeys([]);
    try {
      await invoke('start_shortcut_capture', { target });
    } catch (error) {
      capturingRef.current = null;
      setCapturingTarget(null);
      toast.error('Could not start capture', { description: describe(error) });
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
          toast.success('Shortcut updated', { description: shortcutLabel(chord.keys, platform) });
          return refresh();
        })
        .catch((error) => {
          toast.error('Could not save shortcut', { description: describe(error) });
        });
    });

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.code === 'Escape') {
        e.preventDefault();
        cancelCapture('escape');
      }
    };
    window.addEventListener('keydown', onKeyDown, true);

    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, [capturingTarget, cancelCapture, refresh, platform]);

  const saveFallbackShortcut = useCallback(
    async (next: string) => {
      setFallbackSaving(true);
      try {
        await invoke('set_dictation_fallback_shortcut', { shortcut: next });
        toast.success('Fallback shortcut updated', { description: acceleratorLabel(next, platform) });
        await refresh();
      } catch (error) {
        toast.error('Failed to save fallback shortcut', { description: describe(error) });
      } finally {
        setFallbackSaving(false);
      }
    },
    [refresh, platform],
  );

  useEffect(() => {
    if (!fallbackCapturing) return;

    // A key held down repeats faster than React removes this listener; the first one counts.
    let done = false;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      if (done) return;

      if (e.code === 'Escape') {
        done = true;
        setFallbackCapturing(false);
        setFallbackHint(null);
        return;
      }

      const accelerator = acceleratorFromKeyEvent(e);
      if (!accelerator) {
        // Say why nothing happened. This capture happens in the webview, so the Windows and
        // Command keys can never be the trigger the way they can for the native hold shortcut.
        setFallbackHint(
          e.key === 'Meta'
            ? "The Windows key can't be used here. Hold Ctrl, Alt or Shift and press another key."
            : 'Hold a modifier (Ctrl, Alt or Shift) and press another key.',
        );
        return;
      }

      done = true;
      setFallbackCapturing(false);
      setFallbackHint(null);
      void saveFallbackShortcut(accelerator);
    };

    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [fallbackCapturing, saveFallbackShortcut]);

  const openInputMonitoringSettings = async () => {
    try {
      await invoke('open_system_settings', { preferencePane: 'Privacy_ListenEvent' });
    } catch (error) {
      console.error('Failed to open Input Monitoring settings:', error);
      toast.error('Could not open System Settings', { description: describe(error) });
    }
  };

  const recheckBackend = async () => {
    setRechecking(true);
    try {
      const next = await invoke<BackendStatus>('retry_native_dictation_backend');
      setStatus(next);
      if (next.backend === 'native') {
        toast.success('The dictation shortcuts are active');
        await refresh();
      }
    } catch (error) {
      console.error('Failed to recheck dictation backend:', error);
      toast.error('Could not check again', { description: describe(error) });
    } finally {
      setRechecking(false);
    }
  };

  const deviceName = settingsDeviceName(device);
  const description = `Speak into any text field, on this ${deviceName}.`;

  if (failedToLoad) {
    return (
      <SettingsCard title="Dictation" description={description}>
        <ValueRow title="Shortcut" description="The dictation settings could not be loaded." />
      </SettingsCard>
    );
  }
  if (!prefs || !status) return null;

  const isFallback = status.backend === 'fallback';
  const captureLine = liveKeys.length ? shortcutLabel(liveKeys, platform) : 'Press keys…';

  return (
    <>
      <SettingsCard title="Dictation" description={description}>
        {!migrationDismissed && prefs.migrated_from_legacy && (
          <ButtonRow
            title="Your dictation shortcut moved"
            description={`Your previous shortcut (${acceleratorLabel(prefs.migrated_from_legacy, platform)}) is now the fallback shortcut, used only when the shortcuts below can't run. Hold to dictate and hands-free now start from the defaults.`}
            actionLabel="Got it"
            onAction={() => setMigrationDismissed(true)}
          />
        )}
        {isFallback && (
          <>
            {mac ? (
              <ButtonRow
                title="Input Monitoring permission required"
                description="Skjald needs Input Monitoring to hear the hold and hands-free shortcuts in every app. Allow it in System Settings, then check again."
                actionLabel="Open System Settings"
                onAction={openInputMonitoringSettings}
              />
            ) : (
              <ValueRow
                title={linux ? 'Hold and hands-free shortcuts are not available on Linux' : 'Dictation shortcut listener unavailable'}
                description={
                  linux
                    ? 'Modifier-only shortcuts are not supported on Linux yet. Set the fallback shortcut below instead.'
                    : "The system-wide shortcut listener couldn't start, so dictation uses the fallback shortcut below."
                }
              />
            )}
            {!linux && (
              <ButtonRow
                title="Check again"
                description="Try the hold and hands-free shortcuts again."
                actionLabel={rechecking ? 'Checking…' : 'Check again'}
                onAction={recheckBackend}
                disabled={rechecking}
              />
            )}
          </>
        )}
        <ValueRow
          title="Shortcut"
          description={
            capturingTarget === 'hold'
              ? 'Hold the keys, then release them to save. Esc cancels.'
              : isFallback
                ? 'Not active right now. The fallback shortcut is used.'
                : undefined
          }
          value={capturingTarget === 'hold' ? captureLine : holdShortcutLabel(prefs.hold_shortcut.keys, platform)}
          onPress={isFallback || (capturingTarget !== null && capturingTarget !== 'hold') ? undefined : () => void startCapture('hold')}
        />
      </SettingsCard>

      <SettingsCard title="More dictation settings">
        <ValueRow
          title="Hands-free"
          description={
            capturingTarget === 'handsfree'
              ? 'Hold the hold shortcut and Space, then release to save. Esc cancels.'
              : 'Press this to keep listening without holding a key.'
          }
          value={capturingTarget === 'handsfree' ? captureLine : shortcutLabel(prefs.handsfree_shortcut.keys, platform)}
          onPress={isFallback || (capturingTarget !== null && capturingTarget !== 'handsfree') ? undefined : () => void startCapture('handsfree')}
        />
        <ValueRow
          title="Fallback shortcut"
          description={
            fallbackCapturing
              ? (fallbackHint ?? 'Press a modifier (Ctrl, Alt or Shift) plus another key. Esc cancels.')
              : isFallback
                ? 'In use now, because the shortcuts above are unavailable.'
                : "Used only if the shortcuts above can't run."
          }
          value={fallbackCapturing ? 'Listening…' : acceleratorLabel(prefs.fallback_shortcut, platform)}
          onPress={fallbackSaving || fallbackCapturing ? undefined : () => {
            setFallbackHint(null);
            setFallbackCapturing(true);
          }}
        />
        <SwitchRow
          title="Always show the dictation bar"
          description="Keep the dictation status bar on screen even when you are not dictating."
          checked={appPrefs?.always_show_hud ?? true}
          onCheckedChange={changeAlwaysShowHud}
          disabled={!appPrefs}
        />
        <ValueRow
          title="Vocabulary"
          description="Corrections you make while dictating are learned automatically."
          onPress={() => open('vocabulary')}
        />
        <ValueRow
          title="Model"
          description="Dictation uses the transcription model chosen under Models."
          onPress={() => open('models')}
        />
        <ValueRow
          title="Languages"
          description="Dictation's default and quick-select languages are shared with transcription and outcomes."
          onPress={() => open('transcription')}
        />
      </SettingsCard>
    </>
  );
}
