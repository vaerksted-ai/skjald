import React from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';

/**
 * The first-run canvas: solid paper over the whole window (nothing here is glass, so Reduce
 * Transparency has nothing to swap), content centred, safe areas kept on iPhone and iPad. The
 * Mac has no sidebar to carry its 44 px drag bar yet, so this draws one under the traffic lights.
 */
export function OnboardingContainer({ device, children }: { device: DeviceKind; children: React.ReactNode }) {
  return (
    <div className="fixed inset-0 z-50 animate-fade overflow-y-auto bg-paper text-ink">
      {device === 'mac' && <div data-tauri-drag-region className="fixed inset-x-0 top-0 z-10 h-11" />}
      <div className="flex min-h-full items-center justify-center px-6 pb-[max(3rem,env(safe-area-inset-bottom))] pt-[max(3rem,env(safe-area-inset-top))] md:px-16">
        {children}
      </div>
    </div>
  );
}
