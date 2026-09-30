const FOCUS =
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-paper';

/** The ink button (prototype: radius 12, 14.5/600, 13px 20px). 48 px tall, so a comfortable target. */
export const PRIMARY_BUTTON = `press inline-flex min-h-12 items-center justify-center gap-2.5 rounded-button bg-ink px-5 py-[13px] text-[14.5px] font-semibold text-paper transition-colors hover:bg-ink-hover disabled:cursor-progress disabled:bg-hairline disabled:text-ink-secondary ${FOCUS}`;

/** The outlined button beside it (1.5px hairline, radius 12). */
export const SECONDARY_BUTTON = `press inline-flex min-h-12 items-center justify-center rounded-button border-[1.5px] border-hairline bg-transparent px-[18px] py-3 text-[14.5px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface disabled:opacity-50 ${FOCUS}`;

/** Mono eyebrow, 11px on the first-run screens. */
export const FIRST_RUN_EYEBROW = 'font-mono text-[11px] uppercase tracking-[0.14em] text-ink-muted';

/** The serif paragraph under a first-run title. */
export const FIRST_RUN_BODY = 'font-serif text-[19px] leading-[1.5] text-ink-secondary [text-wrap:pretty] md:text-[21px]';
