'use client';

import { useCallback, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { DeskSettings } from '@/components/desk/DeskSettings';
import { IosSettingsScreen } from '@/components/ios/IosSettingsScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { DEFAULT_SETTINGS_KEY, isSettingsPageAvailable, resolveSettingsKey, type SettingsKey } from './model';
import { SettingsNavProvider, useSettingsDevice } from './nav';
import { PlanProvider } from './plan/PlanProvider';
import { useSettingsFlags } from './useSettingsFlags';

/**
 * Settings for every device: one model (./model), one set of pages
 * (./pages), two layouts. iPhone shows the sheet of rows and pushes a page
 * over it (IosSettingsScreen); iPad and Mac put the rows beside the page
 * in the detail pane (DeskSettings). One level: a row is a page (Announce is a switch).
 *
 * `initial` is the page a route asks for: none opens the list on iPhone and
 * the default page elsewhere. Navigation inside Settings is state, not routes,
 * so switching a group never remounts the shell or pushes history: Done and
 * Back leave Settings for the screen it was opened from.
 *
 * The plan and the Skjald Cloud paywall live here (PlanProvider), inert while the
 * Cloud flag is off. A cloud-only entry point outside Settings would need the
 * provider moved up to the app shell; there is none yet.
 *
 * A page the device does not offer (Developer on iOS) is not shown: the phone gets the sheet,
 * the desk its default page.
 */
export function SettingsRouter({ initial }: { initial?: SettingsKey }) {
  const router = useRouter();
  const phone = useIsIOSPhone();
  const device = useSettingsDevice();
  const flags = useSettingsFlags();
  // null is the phone's list of groups.
  const [page, setPage] = useState<SettingsKey | null>(initial ? resolveSettingsKey(initial) : null);

  const close = useCallback(() => {
    // router.back() strands the user on a blank page when Settings was opened
    // directly (deep link, reload), so fall back to Home.
    if (window.history.length > 1) router.back();
    else router.push('/');
  }, [router]);

  const nav = useMemo(() => ({ device, open: setPage }), [device]);
  const shown = page && isSettingsPageAvailable(page, flags, device) ? page : null;

  return (
    <SettingsNavProvider value={nav}>
      <PlanProvider>
        {phone ? (
          <IosSettingsScreen page={shown} onOpen={setPage} onClose={close} device={device} />
        ) : (
          <DeskSettings page={shown ?? DEFAULT_SETTINGS_KEY} onOpen={setPage} onClose={close} device={device} />
        )}
      </PlanProvider>
    </SettingsNavProvider>
  );
}
