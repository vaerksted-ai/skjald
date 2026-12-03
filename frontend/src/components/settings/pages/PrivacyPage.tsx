'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { deviceWordNow } from '@/hooks/usePlatform';
import { privacyService, type ProcessingRecord } from '@/services/privacyService';
import { cn } from '@/lib/utils';
import { DeleteEverythingDialog } from '../DeleteEverythingDialog';
import { SETTINGS_FLAGS } from '../model';
import { useSettingsNav } from '../nav';
import { VOICES, privacyStatusLine } from '../privacy';
import type { StorageView } from '../retention';
import { ButtonRow, SettingsCard, SwitchRow, ValueRow } from '../rows';
import { ConfirmDialog } from '../ConfirmDialog';
import { toast } from 'sonner';
import { UsageDataRow } from '../rows/UsageDataRow';
import { RetentionCards } from './RetentionCards';
import { OwnVoiceRecorder } from '@/components/onboarding/shared';
import { OWN_VOICE_COPY, ownVoiceAvailable } from '@/lib/ownVoice';
import { ownVoiceService } from '@/services/ownVoiceService';
import { deviceKindNow } from '@/hooks/usePlatform';

/**
 * The card at the top (prototype: a glass card, a dot and one sentence). The dot is cyan while
 * nothing leaves on its own and pink when the record says the transcript or the audio goes to a
 * service. The sentence is `privacyStatusLine`, from the device's own counts and the processing
 * record, never from a fixed promise.
 */
function StatusCard() {
  const [storage, setStorage] = useState<StorageView | null>(null);
  const [record, setRecord] = useState<ProcessingRecord | null>(null);
  const deviceWord = deviceWordNow();

  useEffect(() => {
    invoke<StorageView>('api_get_storage').then(setStorage).catch(console.error);
    privacyService.getProcessingRecord().then(setRecord).catch(console.error);
  }, []);

  if (!storage) return null;
  const { text, leaves } = privacyStatusLine({
    sessions: storage.sessions,
    audioBytes: storage.audioBytes,
    record,
    deviceWord,
  });
  return (
    <div className="glass mb-6 flex items-start gap-3 !rounded-[18px] px-[18px] py-4">
      <span
        aria-hidden
        className={cn(
          'mt-1.5 h-2 w-2 shrink-0 rounded-full',
          leaves ? 'bg-pink shadow-[0_0_10px_rgb(var(--pink))]' : 'bg-cyan shadow-[0_0_10px_rgb(var(--cyan))]',
        )}
      />
      <p className="text-[0.9062rem] leading-[1.5] text-fg [text-wrap:pretty]">{text}</p>
    </div>
  );
}

/**
 * Settings > Privacy (prototype `privacy`): the status card; how long recordings are kept (a
 * segmented control, audio only: transcripts and outcomes stay); "Someone asked to be removed"
 * and "Processing record", which open their own pages while `ENABLE_PRIVACY_TOOLS` is on;
 * "Delete everything" in pink, behind a typed confirmation; and, from the analytics consent, one
 * switch. Legal holds and the storage rows sit under the retention control.
 */
export function PrivacyPage() {
  const { open } = useSettingsNav();
  const [deleting, setDeleting] = useState(false);
  const [forgetting, setForgetting] = useState(false);
  const [remember, setRemember] = useState<boolean | null>(null);
  const canTeachVoice = ownVoiceAvailable(deviceKindNow());
  const [ownVoice, setOwnVoice] = useState<boolean | null>(null);
  const [teaching, setTeaching] = useState(false);
  useEffect(() => {
    if (!canTeachVoice) return;
    let cancelled = false;
    ownVoiceService
      .status()
      .then((on) => !cancelled && setOwnVoice(on))
      .catch(() => !cancelled && setOwnVoice(false));
    return () => {
      cancelled = true;
    };
  }, [canTeachVoice]);
  const removeOwnVoice = async () => {
    try {
      await ownVoiceService.forget();
      setOwnVoice(false);
      setTeaching(false);
    } catch (error) {
      toast.error('Could not remove your voice', { description: String(error) });
    }
  };

  useEffect(() => {
    let cancelled = false;
    privacyService
      .getRememberVoices()
      .then((on) => !cancelled && setRemember(on))
      .catch(() => !cancelled && setRemember(true));
    return () => {
      cancelled = true;
    };
  }, []);

  const changeRemember = async (next: boolean) => {
    const previous = remember;
    setRemember(next);
    try {
      await privacyService.setRememberVoices(next);
    } catch (error) {
      setRemember(previous);
      toast.error('Could not change this setting', { description: String(error) });
    }
  };

  const forget = async () => {
    try {
      const report = await privacyService.forgetVoicePrints();
      toast.success(VOICES.forget.done(report.voicePrintsDeleted));
    } catch (error) {
      toast.error('Could not forget the voice prints', { description: String(error) });
    }
  };

  const rows = (
    <SettingsCard className="mt-2">
      {SETTINGS_FLAGS.privacyTools && (
        <>
          <ValueRow
            title="Someone asked to be removed"
            description="Take a person out of every meeting"
            onPress={() => open('erase')}
          />
          <ValueRow
            title="Processing record"
            description="What was recorded, when, who was told"
            onPress={() => open('record')}
          />
        </>
      )}
      <button
        type="button"
        onClick={() => setDeleting(true)}
        className="flex min-h-11 w-full items-center py-[15px] text-left text-row-title text-pink transition-opacity hover:opacity-80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        Delete everything
      </button>
    </SettingsCard>
  );

  return (
    <>
      <StatusCard />
      <RetentionCards after={rows} />
      <SettingsCard title="Usage data">
        <UsageDataRow />
      </SettingsCard>
      <SettingsCard title={VOICES.title}>
        <SwitchRow
          title={VOICES.remember.title}
          description={remember === false ? VOICES.remember.off : VOICES.remember.on(deviceWordNow())}
          checked={remember ?? true}
          onCheckedChange={changeRemember}
          disabled={remember === null}
        />
        {canTeachVoice && (
          <>
            <ButtonRow
              title={OWN_VOICE_COPY.settingsTitle}
              description={ownVoice ? OWN_VOICE_COPY.settingsOn : OWN_VOICE_COPY.settingsOff}
              actionLabel={ownVoice ? OWN_VOICE_COPY.settingsRedo : OWN_VOICE_COPY.settingsAction}
              onAction={() => setTeaching((on) => !on)}
            />
            {teaching && (
              <div className="py-3">
                <OwnVoiceRecorder onDone={() => setOwnVoice(true)} />
              </div>
            )}
            {ownVoice && (
              <ButtonRow
                title="Remove my voice"
                description="Skjald forgets how you sound"
                actionLabel={OWN_VOICE_COPY.settingsRemove}
                variant="destructive"
                onAction={() => void removeOwnVoice()}
              />
            )}
          </>
        )}
        <ButtonRow
          title={VOICES.forget.title}
          description={VOICES.forget.description}
          actionLabel={VOICES.forget.action}
          variant="destructive"
          onAction={() => setForgetting(true)}
        />
      </SettingsCard>
      <ConfirmDialog
        open={forgetting}
        onOpenChange={setForgetting}
        title={VOICES.forget.confirmTitle}
        body={VOICES.forget.confirmBody}
        confirmLabel={VOICES.forget.confirmLabel}
        onConfirm={forget}
      />
      <DeleteEverythingDialog open={deleting} onOpenChange={setDeleting} />
    </>
  );
}
