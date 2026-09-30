'use client';

import { ButtonRow, SettingsCard } from '../rows';
import { FileLocationRow } from '../rows/FileLocationRow';
import { UsageDataRow } from '../rows/UsageDataRow';
import { SETTINGS_FLAGS, settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';
import { RetentionCards } from './RetentionCards';

/**
 * Settings > Privacy & data. Opens "Someone asked to be removed" (`ErasePage`) and "Processing
 * record" (`ProcessingRecordPage`) while `ENABLE_PRIVACY_TOOLS` is on.
 *
 * Design rows (prototype `privacy`):
 * - "Keep & delete" ("Skjald forgets on the schedule you set."): ChipsRow "Delete audio after" and
 *   "Delete text after" (7 days, 30 days, 90 days, Keep), ValueRow "Next" (what goes on which day).
 *   Also here, from the pre-v4 Storage card, which the design does not place: SwitchRow "Delete
 *   audio after the outcome" and the storage usage with "Free up". (RetentionCards)
 * - "On hold · never auto-deleted" ("A hold survives the schedule, a wipe and a restore. Use it
 *   when a session is evidence."): one ButtonRow per session ("Held since ..." / "Follows the
 *   schedule", Lift hold / Hold). (RetentionCards)
 * - "Requests and records": ButtonRow "Someone asked to be removed" (Start) opens `erase`;
 *   ButtonRow "Processing record" (Open) opens `record`. Rendered only while the flag is on.
 * - "On this <device>": PathRow "Where files live" (Open / Show in Finder); SwitchRow "Share
 *   anonymous usage data" ("Never audio, transcripts, outcomes or file names."). (FileLocationRow,
 *   UsageDataRow)
 */
export function PrivacyPage() {
  const { device, open } = useSettingsNav();
  return (
    <>
      <RetentionCards />
      {SETTINGS_FLAGS.privacyTools && (
        <SettingsCard title="Requests and records">
          <ButtonRow
            title="Someone asked to be removed"
            description="Replace their name, remove their lines, or delete sessions."
            actionLabel="Start"
            onAction={() => open('erase')}
          />
          <ButtonRow
            title="Processing record"
            description="Who processes what, for a DPO or a procurement form."
            actionLabel="Open"
            onAction={() => open('record')}
          />
        </SettingsCard>
      )}
      <SettingsCard title={`On this ${settingsDeviceName(device)}`}>
        <FileLocationRow />
        <UsageDataRow />
      </SettingsCard>
    </>
  );
}
