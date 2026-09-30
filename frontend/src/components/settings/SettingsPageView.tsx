'use client';

import type { ComponentType } from 'react';
import { ConnectionsPage } from './pages/ConnectionsPage';
import { DeveloperPage } from './pages/DeveloperPage';
import { ErasePage } from './pages/ErasePage';
import { GeneralPage } from './pages/GeneralPage';
import { ModelsPage } from './pages/ModelsPage';
import { PlanPage } from './pages/PlanPage';
import { PrivacyPage } from './pages/PrivacyPage';
import { ProcessingRecordPage } from './pages/ProcessingRecordPage';
import { RecordingPage } from './pages/RecordingPage';
import { TranscriptionPage } from './pages/TranscriptionPage';
import { VocabularyPage } from './pages/VocabularyPage';
import { WebhooksPage } from './pages/WebhooksPage';
import { SettingsPage } from './rows';
import { settingsLabel, type SettingsKey } from './model';

const PAGES: Record<SettingsKey, ComponentType> = {
  plan: PlanPage,
  general: GeneralPage,
  recording: RecordingPage,
  transcription: TranscriptionPage,
  connections: ConnectionsPage,
  privacy: PrivacyPage,
  vocabulary: VocabularyPage,
  models: ModelsPage,
  webhooks: WebhooksPage,
  developer: DeveloperPage,
  erase: ErasePage,
  record: ProcessingRecordPage,
};

/** One page's content, the same on every device; the shells add the header and the way back. */
export function SettingsPageView({ page }: { page: SettingsKey }) {
  const Page = PAGES[page];
  return (
    <SettingsPage title={settingsLabel(page)}>
      <Page />
    </SettingsPage>
  );
}
