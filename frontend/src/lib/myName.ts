/**
 * The name of the person using this device, as they typed it when they first said "This is me" on a
 * voice. Kept on the device only. The voice is then named with it like any other voice, so it gets a
 * voice print and later meetings recognise the person by it.
 */
const KEY = 'skjald.my-name';

export function getMyName(): string | null {
  try {
    return localStorage.getItem(KEY)?.trim() || null;
  } catch {
    return null;
  }
}

export function setMyName(name: string): void {
  const trimmed = name.trim();
  try {
    if (trimmed) localStorage.setItem(KEY, trimmed);
  } catch {
    // Storage unavailable: asked again next time.
  }
}
