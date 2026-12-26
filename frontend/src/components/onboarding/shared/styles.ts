const FOCUS =
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background';

/** The one primary action: the sunset pill (prototype: 56 px, white 16/600, pink glow). */
export const PRIMARY_BUTTON = `press inline-flex h-14 items-center justify-center gap-2.5 rounded-full bg-sunset-deep px-6 text-[1rem] font-semibold text-on-sunset shadow-button-primary transition-opacity disabled:cursor-progress disabled:opacity-50 ${FOCUS}`;

/** The glass pill beside it ("Not now"). */
export const SECONDARY_BUTTON = `glass press inline-flex h-14 items-center justify-center px-5 text-[0.9375rem] font-semibold text-fg transition-colors hover:border-cyan/60 disabled:opacity-50 ${FOCUS}`;

/** Mono eyebrow on the first-run screens (prototype: cyan numbers, dim labels). */
export const FIRST_RUN_EYEBROW = 'font-mono text-eyebrow uppercase text-dim';

/** The serif paragraph under a first-run title. */
export const FIRST_RUN_BODY = 'font-serif text-[1.1875rem] leading-[1.5] text-ink-muted [text-wrap:pretty] md:text-[1.3125rem]';

/** The three numbered lines: a cyan mono number, then the text between hairline rules. */
export const FIRST_RUN_POINT = 'flex items-baseline gap-3.5 border-t border-rule py-[13px] text-[0.9375rem] text-ink-muted';
export const FIRST_RUN_POINT_NUMBER = 'font-mono text-eyebrow uppercase text-cyan';
