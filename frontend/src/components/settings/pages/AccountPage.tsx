'use client';

import { useCloudStatus } from '@/services/cloudService';
import { SETTINGS_FLAGS } from '../model';
import { useSettingsNav } from '../nav';
import { ACCOUNT_COPY } from '../account';
import { CloudSignInRows } from './CloudSignInRows';
import { CloudAccountRow, CloudDeleteRow, CloudUsageMeter } from './CloudUsageRows';
import { SettingsCard, SettingsNote } from '../rows';

/**
 * Settings > Account (Connections, behind the Skjald Cloud flag). Signed out: sign in (Apple on iPhone
 * and iPad, an emailed code everywhere). Signed in: the email, the plan, the words used this month,
 * Sign out, and deleting the cloud account behind a typed phrase. Plans and Process on stay on the
 * Skjald Cloud page. A beta key has no account, so it gets Sign out only.
 */
export function AccountPage() {
  const { device } = useSettingsNav();
  const cloud = useCloudStatus(SETTINGS_FLAGS.skjaldCloud);
  if (!SETTINGS_FLAGS.skjaldCloud) return null;
  const status = cloud.status;

  if (!status?.signedIn) {
    return (
      <SettingsCard title="Sign in" description={ACCOUNT_COPY.signedOut}>
        <CloudSignInRows cloud={cloud} device={device} />
      </SettingsCard>
    );
  }

  const beta = status.tokenKind === 'static';
  return (
    <>
      <SettingsCard>
        <CloudAccountRow cloud={cloud} />
      </SettingsCard>
      {!beta && (
        <>
          <SettingsCard>
            <CloudUsageMeter cloud={cloud} />
          </SettingsCard>
          <SettingsCard>
            <CloudDeleteRow cloud={cloud} typedConfirmation />
          </SettingsCard>
        </>
      )}
      <SettingsNote>{beta ? ACCOUNT_COPY.beta : ACCOUNT_COPY.signedIn}</SettingsNote>
    </>
  );
}
