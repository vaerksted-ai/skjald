import React, { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Check, Mic, MicOff, Volume2 } from 'lucide-react';
import { Logo } from '@/components/brand/Logo';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { deviceWordNow, type DeviceKind } from '@/hooks/usePlatform';
import { useCallAudioSupported } from '@/hooks/useCallAudio';
import { deniedCopy, microphoneAnswer, welcomeCopy, welcomeProgress, welcomeView, type WelcomeStage } from '@/lib/firstRun';
import { appleCalendarProblem, appleCalendarService } from '@/services/appleCalendarService';
import { calendarService } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { permissionService, type CallAudioPermission } from '@/services/permissionService';
import { watchService } from '@/services/watchService';
import { showWatchSection } from '@/lib/watch';
import { toast } from 'sonner';
import { OWN_VOICE_COPY, ownVoiceAvailable } from '@/lib/ownVoice';
import { OnboardingProgress } from '../shared/OnboardingProgress';
import {
  FIRST_RUN_BODY,
  FIRST_RUN_POINT,
  FIRST_RUN_POINT_NUMBER,
  PRIMARY_BUTTON,
  SECONDARY_BUTTON,
  OwnVoiceRecorder,
} from '../shared';

/**
 * Step 1 (README v5.1): what Skjald is (Continue), one permissions checklist (my voice, and on a Mac
 * other people's voices), the calendar, then a reminder before each meeting. The microphone and reminder screens explain, then have one
 * neutral Continue that always raises the system prompt and always goes on (App Review 5.1.1(iv): no custom "Allow"
 * button, no "Not now" before a system prompt). A refusal shows the plain explanation instead, with the way back and a way on without recording
 * (the models are still needed to write up imported audio).
 *
 * Continue unlocks once the microphone is allowed. Call audio is optional: if it is left off, the
 * sidebar's permission card still offers it on the first Record.
 */
export function WelcomeStep({ device }: { device: DeviceKind }) {
  const { permissions, setPermissionStatus, setPermissionsSkipped, goNext } = useOnboarding();
  const [stage, setStage] = useState<WelcomeStage>('intro');
  const [busy, setBusy] = useState(false);
  const [voiceSaved, setVoiceSaved] = useState(false);
  // The last screen is the watch, and only while one is paired.
  const [watchPaired, setWatchPaired] = useState(false);
  useEffect(() => {
    let cancelled = false;
    watchService.status().then((status) => !cancelled && setWatchPaired(showWatchSection(status)));
    return () => {
      cancelled = true;
    };
  }, []);
  // A window-focus recheck can arrive while a request is still open.
  const asking = useRef(false);
  const view = welcomeView(permissions.microphone, false);
  // The Mac can record the other side of a call, which macOS gates behind its own permission.
  const hearsCalls = device === 'mac';
  const callAudioBuild = useCallAudioSupported();
  const [callAudio, setCallAudio] = useState<CallAudioPermission | null>(null);
  useEffect(() => {
    if (!hearsCalls) return;
    let cancelled = false;
    permissionService
      .getCallAudio()
      .then((status) => !cancelled && setCallAudio(status))
      .catch((error) => console.error('[Onboarding] System audio status failed:', error));
    return () => {
      cancelled = true;
    };
  }, [hearsCalls]);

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

  const allow = useCallback(async (): Promise<boolean> => {
    if (asking.current) return false;
    asking.current = true;
    setBusy(true);
    try {
      return await askMicrophone();
    } finally {
      asking.current = false;
      setBusy(false);
    }
  }, [askMicrophone]);

  // The one button on the microphone screen: the system asks (once; iOS shows nothing if it already has an answer)
  // and the flow goes on whatever the answer. A refusal lands on the plain explanation (`view === 'denied'`).
  const continueFromMicrophone = useCallback(async () => {
    if (asking.current) return;
    const granted = permissions.microphone === 'authorized' || (await allow());
    // The desktop then teaches Skjald the person's voice (skippable); the phone goes straight on.
    setStage(granted && ownVoiceAvailable(device) ? 'voice' : 'calendar');
  }, [permissions.microphone, allow, device]);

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

  // After the reminders: the watch screen if a watch is paired, else on to the model download.
  const afterReminders = useCallback(() => (watchPaired ? setStage('watch') : goNext()), [watchPaired, goNext]);

  // Explain first, then let the system ask (`start_notification_system` raises the prompt).
  const turnOnReminders = useCallback(async () => {
    setBusy(true);
    try {
      await invoke('start_notification_system');
    } catch (error) {
      console.error('[Onboarding] Notification setup failed:', error);
    } finally {
      setBusy(false);
      afterReminders();
    }
  }, [afterReminders]);

  // Only Google and Outlook connect; a refusal or a closed browser leaves the step where it is.
  // The device's own calendars (iOS only): no sign-in, one system prompt.
  const [appleSupported, setAppleSupported] = useState(false);
  useEffect(() => {
    let cancelled = false;
    appleCalendarService.status().then((status) => !cancelled && setAppleSupported(status.supported));
    return () => {
      cancelled = true;
    };
  }, []);
  const connectApple = useCallback(async () => {
    setBusy(true);
    try {
      const status = await appleCalendarService.connect();
      if (status.state === 'authorized') {
        setStage('notifications');
      } else {
        toast.error('Skjald cannot read your calendars', { description: appleCalendarProblem(status, deviceWordNow()) ?? 'Access was not given.' });
      }
    } catch (error) {
      console.error('[Onboarding] Apple Calendar failed:', error);
      toast.error('Could not use Apple Calendar', { description: String(error) });
    } finally {
      setBusy(false);
    }
  }, []);

  // iPhone and iPad: one Continue that raises the system prompt and goes on whatever the answer (App Review 5.1.1(iv)).
  // Google and Outlook are connected in Settings > Meetings.
  const continueFromCalendar = useCallback(async () => {
    setBusy(true);
    try {
      await appleCalendarService.connect();
    } catch (error) {
      console.error('[Onboarding] Apple Calendar failed:', error);
    } finally {
      setBusy(false);
      setStage('notifications');
    }
  }, []);

  const connectCalendar = useCallback(async (which: 'google' | 'outlook') => {
    setBusy(true);
    try {
      await (which === 'google' ? calendarService : microsoftCalendarService).connect();
      setStage('notifications');
    } catch (error) {
      console.error('[Onboarding] Calendar connection failed:', error);
      toast.error(`Could not connect ${which === 'google' ? 'Google' : 'Outlook'} Calendar`, { description: String(error) });
    } finally {
      setBusy(false);
    }
  }, []);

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
        <OnboardingProgress {...welcomeProgress('microphone', watchPaired)} />
        <span className="glass flex h-[58px] w-[58px] items-center justify-center text-pink">
          <MicOff aria-hidden className="h-6 w-6" strokeWidth={1.8} />
        </span>
        <h1 className="mt-6 text-[1.875rem] font-bold leading-[1.15] tracking-[-0.03em] [text-wrap:pretty]">{copy.title}</h1>
        <p className={`mt-3 ${FIRST_RUN_BODY}`}>{copy.body}</p>
        <div role="note" className="glass mt-[26px] w-full !rounded-card px-4 py-[15px] text-left">
          <div className="font-mono text-eyebrow uppercase text-pink">{copy.pathLabel}</div>
          <div className="mt-2 text-[0.9375rem] leading-[1.5] text-fg">{copy.path}</div>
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

  const copy = welcomeCopy(device, callAudioBuild);
  const progress = <OnboardingProgress {...welcomeProgress(stage, watchPaired)} />;
  if (stage === 'microphone') {
    const { permissions: p } = copy;
    const micOn = permissions.microphone === 'authorized';
    const callsOn = callAudio?.status === 'granted';
    const askCallAudio = async () => {
      setBusy(true);
      try {
        setCallAudio(await permissionService.requestCallAudio());
      } catch (error) {
        console.error('[Onboarding] System audio request failed:', error);
      } finally {
        setBusy(false);
      }
    };
    const row = (label: string, on: boolean, action: string | null, ask: () => void, icon: React.ReactNode) => (
      <li className="flex items-center justify-between gap-4 px-4 py-4">
        <span className="flex items-center gap-3 text-[1rem] text-fg">
          <span aria-hidden className="text-dim">{icon}</span>
          {label}
        </span>
        {on ? (
          <span className="glass inline-flex items-center gap-1.5 px-3.5 py-2 text-[0.875rem] font-semibold text-cyan">
            <Check aria-hidden className="h-4 w-4" strokeWidth={2.2} />
            {p.enabled}
          </span>
        ) : action ? (
          <button type="button" onClick={ask} disabled={busy} aria-busy={busy} className={SECONDARY_BUTTON}>
            {action}
          </button>
        ) : null}
      </li>
    );
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{p.title}</h1>
        <p className={FIRST_RUN_BODY}>{p.body}</p>
        <ul className="glass !rounded-card divide-y divide-glass-edge">
          {row(p.mine, micOn, null, () => {}, <Mic aria-hidden className="h-5 w-5" />)}
          {p.others !== null &&
            callAudio?.supported !== false &&
            row(p.others, callsOn, p.allowSystemAudio, () => void askCallAudio(), <Volume2 aria-hidden className="h-5 w-5" />)}
        </ul>
        <p className="text-[0.8125rem] leading-[1.5] text-dim">{p.footnote}</p>
        <div className="flex gap-2.5">
          <button type="button" onClick={() => void continueFromMicrophone()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.next}
          </button>
        </div>
      </div>
    );
  }
  if (stage === 'voice') {
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{OWN_VOICE_COPY.title}</h1>
        <p className={FIRST_RUN_BODY}>{OWN_VOICE_COPY.body}</p>
        <OwnVoiceRecorder onDone={() => setVoiceSaved(true)} />
        <div className="flex gap-2.5">
          <button type="button" onClick={() => setStage('calendar')} className={voiceSaved ? `${PRIMARY_BUTTON} flex-1` : SECONDARY_BUTTON}>
            {voiceSaved ? OWN_VOICE_COPY.next : OWN_VOICE_COPY.skip}
          </button>
        </div>
      </div>
    );
  }
  if (stage === 'calendar' && appleSupported && (device === 'iphone' || device === 'ipad')) {
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.calendar.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.calendar.body}</p>
        <ul className="mt-1.5">
          {copy.calendar.devicePoints.map((point) => (
            <li key={point.n} className={FIRST_RUN_POINT}>
              <span className={FIRST_RUN_POINT_NUMBER}>{point.n}</span>
              <span>{point.text}</span>
            </li>
          ))}
        </ul>
        <div className="mt-1.5 flex gap-2.5">
          <button type="button" onClick={() => void continueFromCalendar()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.next}
          </button>
        </div>
      </div>
    );
  }
  if (stage === 'calendar') {
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.calendar.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.calendar.body}</p>
        <ul className="mt-1.5">
          {copy.calendar.points.map((point) => (
            <li key={point.n} className={FIRST_RUN_POINT}>
              <span className={FIRST_RUN_POINT_NUMBER}>{point.n}</span>
              <span>{point.text}</span>
            </li>
          ))}
        </ul>
        <div className="mt-1.5 flex flex-col gap-2.5">
          {appleSupported && (
            <button type="button" onClick={() => void connectApple()} disabled={busy} aria-busy={busy} className={PRIMARY_BUTTON}>
              {copy.calendar.apple}
            </button>
          )}
          <button
            type="button"
            onClick={() => void connectCalendar('google')}
            disabled={busy}
            aria-busy={busy}
            className={appleSupported ? SECONDARY_BUTTON : PRIMARY_BUTTON}
          >
            {copy.calendar.google}
          </button>
          <div className="flex gap-2.5">
            <button type="button" onClick={() => void connectCalendar('outlook')} disabled={busy} className={`${SECONDARY_BUTTON} flex-1`}>
              {copy.calendar.outlook}
            </button>
            <button type="button" onClick={() => setStage('notifications')} disabled={busy} className={SECONDARY_BUTTON}>
              {copy.notNow}
            </button>
          </div>
        </div>
      </div>
    );
  }
  if (stage === 'notifications') {
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.notifications.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.notifications.body}</p>
        <div className="mt-1.5 flex gap-2.5">
          <button type="button" onClick={() => void turnOnReminders()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.next}
          </button>
        </div>
      </div>
    );
  }
  if (stage === 'watch') {
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.watch.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.watch.body}</p>
        <ul className="mt-1.5">
          {copy.watch.points.map((point) => (
            <li key={point.n} className={FIRST_RUN_POINT}>
              <span className={FIRST_RUN_POINT_NUMBER}>{point.n}</span>
              <span>{point.text}</span>
            </li>
          ))}
        </ul>
        <div className="mt-1.5 flex gap-2.5">
          <button type="button" onClick={goNext} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.watch.install}
          </button>
          <button type="button" onClick={goNext} className={SECONDARY_BUTTON}>
            {copy.watch.none}
          </button>
        </div>
      </div>
    );
  }
  const screen = { title: copy.title, body: copy.body, points: copy.points };

  return (
    <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
      {progress}
      <Logo size={56} />
      <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{screen.title}</h1>
      <p className={FIRST_RUN_BODY}>{screen.body}</p>
      <ul className="mt-1.5">
        {screen.points.map((point) => (
          <li key={point.n} className={FIRST_RUN_POINT}>
            <span className={FIRST_RUN_POINT_NUMBER}>{point.n}</span>
            <span>{point.text}</span>
          </li>
        ))}
      </ul>
      <div className="mt-1.5 flex gap-2.5">
        <button type="button" onClick={() => setStage('microphone')} className={`${PRIMARY_BUTTON} flex-1`}>
          {copy.next}
        </button>
      </div>
    </div>
  );
}
