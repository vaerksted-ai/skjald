/** Today as `YYYY-MM-DD` in the local time zone (what `<input type="date">` speaks). */
export function todayLocalISO(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/**
 * The date to send with an import: `null` (meaning "now", with the real time) when the
 * field still shows today, else the chosen day. The core places a plain day at noon.
 */
export function importDateForCore(chosen: string, today: string = todayLocalISO()): string | null {
  return /^\d{4}-\d{2}-\d{2}$/.test(chosen) && chosen !== today ? chosen : null;
}
