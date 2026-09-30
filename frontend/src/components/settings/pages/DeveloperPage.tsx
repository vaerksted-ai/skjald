'use client';

import { LocalApiSettings } from '@/components/LocalApiSettings';
import { WebhookSettings } from '@/components/WebhookSettings';
import { DestinationsCard } from '../DestinationsCard';
import { SettingsCard, SettingsEyebrow, SettingsNote, ValueRow } from '../rows';
import { FileLocationRow } from '../rows/FileLocationRow';
import { ModelsPage } from './ModelsPage';
import { RecordingPage } from './RecordingPage';

/**
 * Settings > Developer, desktop only (`settingsFeature('developer')`; README section 4, "Fold"):
 * what v5 hides from the person who just wants to record. Nothing was removed, it moved here:
 *
 * - Models: the speech model and the model that writes outcomes (`ModelsPage`, with everything
 *   in ModelSettingsModal). iPhone and iPad have no picker: the models are chosen by the device
 *   (onboarding's recommendation) and Skjald Cloud offers the larger one.
 * - Audio: microphone, call audio, "where you record", save audio and, on desktop, dictation
 *   (`RecordingPage`).
 * - Storage: where files live.
 * - Local API: a localhost API for scripts on this machine.
 * - Webhooks: the list with each destination's tag rule, and the raw events with the test ping,
 *   delivery history and signing secret. "Where outcomes go" has the switches.
 */
export function DeveloperPage() {
  return (
    <>
      <LocalApiSettings lead={<ValueRow title="Models" description="Chosen automatically." value="Auto" />} />
      <div className="mb-4 mt-2 border-t border-rule pt-4">
        <SettingsEyebrow>Advanced</SettingsEyebrow>
        <SettingsNote className="mt-0">
          What Skjald keeps out of the way: the models, the audio devices, dictation and the raw webhooks.
        </SettingsNote>
      </div>
      <ModelsPage />
      <RecordingPage />
      <SettingsCard title="Storage">
        <FileLocationRow />
      </SettingsCard>
      <DestinationsCard />
      <WebhookSettings />
    </>
  );
}
