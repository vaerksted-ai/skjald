import { useState, useEffect } from 'react';

export type Platform = 'macos' | 'windows' | 'linux' | 'unknown';

// Extend Window type to include Tauri internals
declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

/**
 * Detect platform from user agent (fallback method)
 */
function detectPlatformFromUserAgent(): Platform {
  if (typeof navigator === 'undefined') return 'unknown';

  const userAgent = navigator.userAgent.toLowerCase();
  if (userAgent.includes('mac')) {
    return 'macos';
  } else if (userAgent.includes('win')) {
    return 'windows';
  } else if (userAgent.includes('linux')) {
    return 'linux';
  }
  return 'unknown';
}

/**
 * Hook to detect the current platform
 * Uses Tauri's OS plugin if available, falls back to user agent detection
 * @returns The current platform
 */
export function usePlatform(): Platform {
  const [currentPlatform, setCurrentPlatform] = useState<Platform>(() => detectPlatformFromUserAgent());

  useEffect(() => {
    async function detectPlatform() {
      // Check if Tauri is available
      if (typeof window === 'undefined' || !window.__TAURI_INTERNALS__) {
        // Not in Tauri environment, use user agent
        setCurrentPlatform(detectPlatformFromUserAgent());
        return;
      }

      try {
        // Dynamically import to avoid SSR issues
        const { platform } = await import('@tauri-apps/plugin-os');
        const platformName = await platform();

        // Map Tauri's platform names to our simplified types
        switch (platformName) {
          case 'macos':
          case 'ios':
            setCurrentPlatform('macos');
            break;
          case 'windows':
            setCurrentPlatform('windows');
            break;
          case 'linux':
          case 'android':
            setCurrentPlatform('linux');
            break;
          default:
            setCurrentPlatform('unknown');
        }
      } catch (error) {
        console.warn('[usePlatform] Tauri platform detection failed, using user agent:', error);
        setCurrentPlatform(detectPlatformFromUserAgent());
      }
    }

    detectPlatform();
  }, []);

  return currentPlatform;
}

/**
 * Simple helper to check if the current platform is Linux
 * @returns true if running on Linux
 */
export function useIsLinux(): boolean {
  const currentPlatform = usePlatform();
  return currentPlatform === 'linux';
}

// Set localStorage['skjald.ios-shell'] = '1' to force the phone shell in a desktop
// browser (`pnpm run dev`), so the iOS navigation can be iterated on without a device.
const IOS_SHELL_OVERRIDE_KEY = 'skjald.ios-shell';

/** Non-hook form of useIsIOSPhone, for code that runs outside render (e.g. after a save). */
export function isIOSPhoneNow(): boolean {
  if (typeof navigator === 'undefined') return false;
  try {
    if (window.localStorage.getItem(IOS_SHELL_OVERRIDE_KEY) === '1') return true;
  } catch {
    // Storage unavailable - fall through to UA detection.
  }
  return /iPhone|iPod/.test(navigator.userAgent);
}

/**
 * True on iPhone-class devices, where the app swaps the desktop sidebar for the
 * top navigation bar (see components/ios/IosShell).
 *
 * Deliberately user-agent based rather than going through `@tauri-apps/plugin-os`:
 * the JS package is installed but the Rust `tauri-plugin-os` is never registered, so
 * `platform()` rejects and usePlatform() already falls back to the user agent anyway.
 *
 * iPad is intentionally excluded and keeps the desktop sidebar - its WKWebView reports
 * either "iPad" or, in the default desktop content mode, "Macintosh", and neither matches.
 */
export function useIsIOSPhone(): boolean {
  // Starts false so the statically exported HTML and the first client render agree;
  // the effect corrects it on mount, one frame later.
  const [isIOSPhone, setIsIOSPhone] = useState(false);

  useEffect(() => {
    if (typeof navigator === 'undefined') return;

    try {
      if (window.localStorage.getItem(IOS_SHELL_OVERRIDE_KEY) === '1') {
        setIsIOSPhone(true);
        return;
      }
    } catch {
      // Private mode / storage disabled - fall through to UA detection.
    }

    setIsIOSPhone(/iPhone|iPod/.test(navigator.userAgent));
  }, []);

  return isIOSPhone;
}

/** The device class the copy speaks about ("removed from this Mac"). */
export type DeviceKind = 'iphone' | 'ipad' | 'mac' | 'other';

/**
 * User-agent based, like isIOSPhoneNow. An iPad in desktop content mode reports
 * "Macintosh" but, unlike a Mac, has a touch screen.
 */
export function deviceKindNow(): DeviceKind {
  if (typeof navigator === 'undefined') return 'other';
  if (isIOSPhoneNow()) return 'iphone';
  const ua = navigator.userAgent;
  if (/iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return 'ipad';
  if (/Macintosh|Mac OS X/.test(ua)) return 'mac';
  return 'other';
}

const DEVICE_WORD: Record<DeviceKind, string> = { iphone: 'phone', ipad: 'iPad', mac: 'Mac', other: 'computer' };

/** "phone", "iPad", "Mac" or "computer", as in "The recording stays on this Mac." */
export function deviceWordNow(): string {
  return DEVICE_WORD[deviceKindNow()];
}

/** iPhone and iPad record the room only; the Mac (and other desktops) also the call. */
export function hearsSystemAudioNow(): boolean {
  const kind = deviceKindNow();
  return kind === 'mac' || kind === 'other';
}
