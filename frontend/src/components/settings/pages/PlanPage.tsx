'use client';

import { SettingsCard, ValueRow } from '../rows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

/**
 * Settings > Plan. Everything is free on the device: unlimited recording,
 * transcription, outcomes, Ask and export, no account.
 *
 * Design rows (prototype `plan`, free): "Your plan" card with one ValueRow,
 * Free / "Current plan". Skjald Cloud (the optional plan card, the paywall's
 * "Try Skjald Cloud" and, on Cloud, "Words used" MeterRow, the two cloud
 * switches and "Stop at 100 000 words") is step 7, behind a feature flag, and
 * has no UI here yet: Skjald Cloud has no backend.
 */
export function PlanPage() {
  const { device } = useSettingsNav();
  return (
    <SettingsCard title="Your plan">
      <ValueRow
        title="Free"
        description={`Recording, transcription and outcomes on this ${settingsDeviceName(device)}. Unlimited, no account.`}
        value="Current plan"
      />
    </SettingsCard>
  );
}
