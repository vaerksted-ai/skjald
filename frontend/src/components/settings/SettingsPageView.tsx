'use client';

import type { ComponentType } from 'react';
import { CalendarSettings } from '@/components/CalendarSettings';
import { AccountPage } from './pages/AccountPage';
import { AppleWatchPage } from './pages/AppleWatchPage';
import { CloudPage } from './pages/CloudPage';
import { DestinationsPage } from './pages/DestinationsPage';
import { DeveloperPage } from './pages/DeveloperPage';
import { ErasePage } from './pages/ErasePage';
import { GeneralPage } from './pages/GeneralPage';
import { LanguagePage } from './pages/LanguagePage';
import { ModelsPage } from './pages/ModelsPage';
import { NotificationsPage } from './pages/NotificationsPage';
import { PrivacyPage } from './pages/PrivacyPage';
import { PermissionsPage } from './pages/PermissionsPage';
import { ProcessingRecordPage } from './pages/ProcessingRecordPage';
import { SettingsPage } from './rows';
import { settingsTitle, type SettingsKey } from './model';

const PAGES: Record<SettingsKey, ComponentType> = {
  language: LanguagePage,
  destinations: DestinationsPage,
  calendar: CalendarSettings,
  general: GeneralPage,
  watch: AppleWatchPage,
  notifications: NotificationsPage,
  permissions: PermissionsPage,
  privacy: PrivacyPage,
  account: AccountPage,
  cloud: CloudPage,
  models: ModelsPage,
  developer: DeveloperPage,
  erase: ErasePage,
  record: ProcessingRecordPage,
};

/** One page's content, the same on every device; the shells add the header and the way back. */
export function SettingsPageView({ page }: { page: SettingsKey }) {
  const Page = PAGES[page];
  return (
    <SettingsPage title={settingsTitle(page)}>
      <Page />
    </SettingsPage>
  );
}
