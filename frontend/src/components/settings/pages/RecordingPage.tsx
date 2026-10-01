'use client';

import { SettingsCard } from '../rows';
import { AudioDeviceRow } from '../rows/AudioDeviceRow';
import { CallAudioRow } from '../rows/CallAudioRow';
import { SaveAudioRow } from '../rows/SaveAudioRow';
import { WhereYouRecordRow } from '../rows/WhereYouRecordRow';
import { settingsFeature } from '../model';
import { useSettingsNav } from '../nav';
import { DictationCards } from './DictationCards';

/**
 * Settings > Recording (prototype `recording`).
 *
 * - "Audio": Microphone (opens the device list), Call audio (real on a Mac, an explanation on
 *   iPhone and iPad, absent on Windows and Linux), and "Where you record".
 *   "Announce the recording" is not shown: the core has no setting for it, the announcement
 *   always shows when you press Record.
 * - "More audio settings": what the design does not place but the app can do today. The system
 *   audio device (desktop) and "Save audio recordings".
 * - "Dictation" (desktop only, see DictationCards).
 */
export function RecordingPage() {
  const { device } = useSettingsNav();
  return (
    <>
      <SettingsCard title="Audio">
        <AudioDeviceRow role="microphone" />
        <CallAudioRow />
        <WhereYouRecordRow />
      </SettingsCard>

      <SettingsCard title="More audio settings">
        {settingsFeature('callAudio', device) && <AudioDeviceRow role="system" />}
        <SaveAudioRow />
      </SettingsCard>

      {settingsFeature('dictation', device) && <DictationCards />}
    </>
  );
}
