import React from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';

/**
 * The first-run canvas: the page ground over the whole window with the prototype's violet and
 * pink glow at the top, content centred, safe areas kept on iPhone and iPad. The Mac has no
 * sidebar to carry its 44 px drag bar yet, so this draws one under the traffic lights.
 */
export function OnboardingContainer({ device, children }: { device: DeviceKind; children: React.ReactNode }) {
  return (
    <div className="fixed inset-0 z-50 animate-fade overflow-y-auto bg-page text-fg">
      {/* The glow is decoration: two brand hues at low alpha, fading to the ground. */}
      <div
        aria-hidden
        className="pointer-events-none absolute -top-40 left-0 right-0 h-[420px] bg-[radial-gradient(ellipse_at_50%_0%,#7A4BFF4D_0%,#FF4FA31F_45%,transparent_75%)]"
      />
      {device === 'mac' && <div data-tauri-drag-region className="fixed inset-x-0 top-0 z-10 h-11" />}
      <div className="relative flex min-h-full items-center justify-center px-8 pb-[max(3rem,env(safe-area-inset-bottom))] pt-[max(3rem,env(safe-area-inset-top))] md:px-16">
        {children}
      </div>
    </div>
  );
}
