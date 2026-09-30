import type { SessionLine, SessionView } from '@/services/sessionService';

export type TranscriptRow =
  | { kind: 'line'; line: SessionLine; next: number | null }
  | { kind: 'gap'; key: string; label: string };

/** "1 min 40", "40 s". */
export function gapLength(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  if (m === 0) return `${s} s`;
  return s ? `${m} min ${s}` : `${m} min`;
}

/**
 * The transcript's rows: every line, with the gaps ("Gap · 1 min 40 · call") placed where
 * they happened. `next` is the moment of the following timed line, so the player can tell
 * which line is being said.
 */
export function transcriptRows(session: Pick<SessionView, 'lines' | 'extras'>): TranscriptRow[] {
  const gaps = [...session.extras.gaps].sort((a, b) => a.t - b.t);
  const rows: TranscriptRow[] = [];
  let g = 0;
  const gapRow = (i: number): TranscriptRow => ({
    kind: 'gap',
    key: `gap-${i}`,
    label: `Gap · ${gapLength(gaps[i].duration)} · ${gaps[i].reason}`,
  });
  session.lines.forEach((line, i) => {
    while (g < gaps.length && line.t !== null && gaps[g].t <= line.t) rows.push(gapRow(g++));
    const next = session.lines.slice(i + 1).find((l) => l.t !== null)?.t ?? null;
    rows.push({ kind: 'line', line, next });
  });
  while (g < gaps.length) rows.push(gapRow(g++));
  return rows;
}
