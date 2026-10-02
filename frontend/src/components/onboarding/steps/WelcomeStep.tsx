import React, { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { MicOff } from 'lucide-react';
import { Logo } from '@/components/brand/Logo';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { deviceWordNow, type DeviceKind } from '@/hooks/usePlatform';
import { deniedCopy, microphoneAnswer, welcomeCopy, welcomeProgress, welcomeView, type WelcomeStage } from '@/lib/firstRun';
import { appleCalendarProblem, appleCalendarService } from '@/services/appleCalendarService';
import { calendarService } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { permissionService } from '@/services/permissionService';
import { watchService } from '@/services/watchService';
import { showWatchSection } from '@/lib/watch';
import { toast } from 'sonner';
import { OnboardingProgress } from '../shared/OnboardingProgress';
import {
  FIRST_RUN_BODY,
  FIRST_RUN_POINT,
  FIRST_RUN_POINT_NUMBER,
  PRIMARY_BUTTON,
  SECONDARY_BUTTON,
} from '../shared';

/**
 * Step 1, three screens (README v5.1): what Skjald is (Continue), the microphone
 * (Allow microphone), then a reminder before each meeting (Turn on reminders). "Not now" on either goes on to the model download without recording. A
 * refusal shows the plain explanation instead, with the way back and a way on without recording
 * (the models are still needed to write up imported audio).
 *
 * Only the microphone is asked for here. The Mac's System Audio Recording permission is asked on
 * the first Record, from the sidebar's permission card, not in onboarding (README section 5).
 */
export function WelcomeStep({ device }: { device: DeviceKind }) {
  const { permissions, setPermissionStatus, setPermissionsSkipped, goNext } = useOnboarding();
  const [stage, setStage] = useState<WelcomeStage>('intro');
  const [busy, setBusy] = useState(false);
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

  const allow = useCallback(async () => {
    if (asking.current) return;
    asking.current = true;
    setBusy(true);
    try {
      if (await askMicrophone()) setStage(hearsCalls ? 'callAudio' : 'calendar');
    } finally {
      asking.current = false;
      setBusy(false);
    }
  }, [askMicrophone, goNext, hearsCalls]);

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
        <h1 className="mt-6 text-[30px] font-bold leading-[1.15] tracking-[-0.03em] [text-wrap:pretty]">{copy.title}</h1>
        <p className={`mt-3 ${FIRST_RUN_BODY}`}>{copy.body}</p>
        <div role="note" className="glass mt-[26px] w-full !rounded-card px-4 py-[15px] text-left">
          <div className="font-mono text-eyebrow uppercase text-pink">{copy.pathLabel}</div>
          <div className="mt-2 text-[15px] leading-[1.5] text-fg">{copy.path}</div>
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
  const onMicrophone = stage === 'microphone';
  const progress = <OnboardingProgress {...welcomeProgress(stage, watchPaired, hearsCalls)} />;
  if (stage === 'callAudio' && copy.callAudio) {
    // Either answer moves on: a refusal leaves the permission card in the sidebar for later.
    const askCallAudio = async () => {
      setBusy(true);
      try {
        await permissionService.requestCallAudio();
      } catch (error) {
        console.error('[Onboarding] System audio request failed:', error);
      } finally {
        setBusy(false);
        setStage('calendar');
      }
    };
    return (
      <div key={stage} className="flex w-full max-w-[520px] animate-fade flex-col gap-[22px]">
        {progress}
        <Logo size={56} />
        <h1 className="text-onboarding-phone leading-[1.02] [text-wrap:pretty] md:text-onboarding">{copy.callAudio.title}</h1>
        <p className={FIRST_RUN_BODY}>{copy.callAudio.body}</p>
        <ul className="mt-1.5">
          {copy.callAudio.points.map((point) => (
            <li key={point.n} className={FIRST_RUN_POINT}>
              <span className={FIRST_RUN_POINT_NUMBER}>{point.n}</span>
              <span>{point.text}</span>
            </li>
          ))}
        </ul>
        <div className="mt-1.5 flex gap-2.5">
          <button type="button" onClick={() => void askCallAudio()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.callAudio.allow}
          </button>
          <button type="button" onClick={() => setStage('calendar')} disabled={busy} className={SECONDARY_BUTTON}>
            {copy.notNow}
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
            {copy.notifications.turnOn}
          </button>
          <button type="button" onClick={afterReminders} className={SECONDARY_BUTTON}>
            {copy.notNow}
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
  const screen = onMicrophone
    ? { title: copy.microphone.title, body: copy.microphone.body, points: copy.microphone.points }
    : { title: copy.title, body: copy.body, points: copy.points };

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
        {onMicrophone ? (
          <button type="button" onClick={() => void allow()} disabled={busy} aria-busy={busy} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.microphone.allow}
          </button>
        ) : (
          <button type="button" onClick={() => setStage('microphone')} className={`${PRIMARY_BUTTON} flex-1`}>
            {copy.next}
          </button>
        )}
        <button type="button" onClick={skip} className={SECONDARY_BUTTON}>
          {copy.notNow}
        </button>
      </div>
    </div>
  );
}
