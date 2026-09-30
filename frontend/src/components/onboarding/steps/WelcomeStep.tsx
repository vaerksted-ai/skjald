import React, { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { MicOff } from 'lucide-react';
import { useOnboarding } from '@/contexts/OnboardingContext';
import type { DeviceKind } from '@/hooks/usePlatform';
import {
  callAudioAnswer,
  deniedCopy,
  microphoneAnswer,
  permissionsToAsk,
  welcomeCopy,
  welcomeView,
} from '@/lib/firstRun';
import { permissionService } from '@/services/permissionService';
import { FIRST_RUN_BODY, FIRST_RUN_EYEBROW, PRIMARY_BUTTON, SECONDARY_BUTTON } from '../shared';

/**
 * Step 1: what Skjald is, and the ask. Allow requests the microphone and, on a Mac, System
 * Audio Recording for the far end of a call. A refusal, or "Not now", shows the plain
 * explanation instead, with the way back and a way on without recording (the models are still
 * needed to write up imported audio).
 */
export function WelcomeStep({ device }: { device: DeviceKind }) {
  const { permissions, setPermissionStatus, setPermissionsSkipped, goNext } = useOnboarding();
  const [declined, setDeclined] = useState(false);
  const [busy, setBusy] = useState(false);
  // A window-focus recheck can arrive while a request is still open.
  const asking = useRef(false);
  const view = welcomeView(permissions.microphone, declined);

  const askMicrophone = useCallback(async (): Promise<boolean> => {
    let granted: boolean | null = null;
    try {
      granted = await invoke<boolean>('trigger_microphone_permission');
    } catch (error) {
      console.error('[Onboarding] Microphone request failed:', error);
    }
    const answer = microphoneAnswer(granted);
    setPermissionStatus('microphone', answer);
    return answer === 'authorized';
  }, [setPermissionStatus]);

  // Granted: on a Mac also ask for call audio (the system prompt, or System Settings when it
  // was refused before), then go on. Whatever the answer, recording the room already works;
  // the sidebar says so when calls will not be heard.
  const goOn = useCallback(async () => {
    if (permissionsToAsk(device).includes('callAudio')) {
      try {
        setPermissionStatus('systemAudio', callAudioAnswer(await permissionService.requestCallAudio()));
      } catch (error) {
        console.error('[Onboarding] Call audio request failed:', error);
        setPermissionStatus('systemAudio', 'denied');
      }
    }
    goNext();
  }, [device, goNext, setPermissionStatus]);

  const allow = useCallback(async () => {
    if (asking.current) return;
    asking.current = true;
    setBusy(true);
    try {
      if (await askMicrophone()) {
        setDeclined(false);
        await goOn();
      }
    } finally {
      asking.current = false;
      setBusy(false);
    }
  }, [askMicrophone, goOn]);

  // Coming back from System Settings: look again. Only after a real refusal; before Skjald has
  // asked, a look would raise the system prompt out of nowhere.
  const recheck = useRef(allow);
  recheck.current = allow;
  const refused = permissions.microphone === 'denied';
  useEffect(() => {
    if (view !== 'denied' || !refused) return;
    const onFocus = () => void recheck.current();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [view, refused]);

  const skip = () => {
    setPermissionsSkipped(true);
    goNext();
  };

  if (view === 'denied') {
    const copy = deniedCopy(device, permissions.microphone !== 'not_determined');
    const act = () => {
      if (copy.action.kind === 'open-settings') {
        invoke('open_system_settings', { preferencePane: 'Privacy_Microphone' }).catch((error) =>
          console.error('[Onboarding] Could not open System Settings:', error),
        );
        return;
      }
      void allow();
    };
    return (
      <div className="flex w-full max-w-[500px] animate-fade flex-col items-center text-center">
        <span className="flex h-[58px] w-[58px] items-center justify-center rounded-full border-[1.5px] border-hairline text-signal">
          <MicOff aria-hidden className="h-6 w-6" strokeWidth={1.8} />
        </span>
        <h1 className="mt-6 text-[30px] font-bold leading-[1.15] tracking-[-0.03em] [text-wrap:pretty]">{copy.title}</h1>
        <p className={`mt-3 ${FIRST_RUN_BODY}`}>{copy.body}</p>
        <div role="note" className="mt-[26px] w-full rounded-field border border-hairline px-4 py-[15px] text-left">
          <div className="font-mono text-eyebrow uppercase text-ink-muted">{copy.pathLabel}</div>
          <div className="mt-2 text-[15px] leading-[1.5] text-ink">{copy.path}</div>
        </div>
        <div className="mt-6 flex flex-wrap justify-center gap-2.5">
          <button type="button" onClick={skip} className={SECONDARY_BUTTON}>
            {copy.skip}
          </button>
          <button type="button" onClick={act} disabled={busy} aria-busy={busy} className={PRIMARY_BUTTON}>
            {copy.action.label}
          </button>
        </div>
      </div>
    );
  }

  const copy = welcomeCopy(device);
  return (
    <div className="grid w-full max-w-[1000px] animate-fade items-end gap-7 lg:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)] lg:gap-[72px]">
      <div className="flex flex-col gap-5">
        <div className={FIRST_RUN_EYEBROW}>{copy.eyebrow}</div>
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.body}</p>
      </div>
      <div className="flex flex-col">
        <ul>
          {copy.points.map((point) => (
            <li key={point.n} className="flex items-baseline gap-3 border-t border-hairline py-3.5 text-[15px] text-ink-secondary">
              <span className="font-mono text-[11px] text-ink-muted">{point.n}</span>
              <span>{point.text}</span>
            </li>
          ))}
        </ul>
        <div className="mt-[22px] flex gap-2.5">
          <button type="button" onClick={() => void allow()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.allow}
          </button>
          <button type="button" onClick={() => setDeclined(true)} className={SECONDARY_BUTTON}>
            {copy.notNow}
          </button>
        </div>
      </div>
    </div>
  );
}
