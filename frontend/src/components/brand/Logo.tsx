import type { CSSProperties } from 'react'

/**
 * The Skjald mark: three white bars on a disc (design_handoff_skjald_v5, Skjald Brand).
 * Proportions are of the disc: gap 7.5 %, bar width 8.3 %, side bars 31 %, centre 52.5 %,
 * except at the Brand sheet's small sizes (56 / 32 / 16 px), which it draws with the bars a
 * little heavier so they stay legible; `logoGeometry` reproduces those exactly.
 * `sunset` is the default disc; `ink` is the light-theme disc (dark disc, pink centre bar);
 * `outline` is the print variant; `on-sunset` is a white disc with pink bars for use on
 * the sunset-deep ground.
 */
export type LogoVariant = 'sunset' | 'ink' | 'outline' | 'on-sunset'

/** The Brand sheet's exact bar geometry (px) at its four reference sizes. */
export const LOGO_REFERENCE: Record<number, LogoGeometry> = {
  120: { bar: 10, gap: 9, side: 37.2, centre: 63 },
  56: { bar: 5, gap: 4.5, side: 17.4, centre: 29.4 },
  32: { bar: 3, gap: 2.7, side: 9.9, centre: 16.8 },
  16: { bar: 1.5, gap: 1.5, side: 5, centre: 8.4 },
}

export interface LogoGeometry {
  bar: number
  gap: number
  side: number
  centre: number
}

/**
 * Bar geometry for a disc of `size` px: the Brand sheet's values at 120 / 56 / 32 / 16,
 * and between (or beyond) them the ratios interpolated linearly by size, so nothing jumps.
 */
export function logoGeometry(size: number): LogoGeometry {
  const exact = LOGO_REFERENCE[size]
  if (exact) return exact
  const sizes = Object.keys(LOGO_REFERENCE).map(Number).sort((a, b) => a - b)
  const lo = [...sizes].reverse().find((s) => s < size) ?? sizes[0]
  const hi = sizes.find((s) => s > size) ?? sizes[sizes.length - 1]
  const t = lo === hi ? 0 : Math.min(1, Math.max(0, (size - lo) / (hi - lo)))
  const at = (k: keyof LogoGeometry) => {
    const a = LOGO_REFERENCE[lo][k] / lo
    const b = LOGO_REFERENCE[hi][k] / hi
    return (a + (b - a) * t) * size
  }
  return { bar: at('bar'), gap: at('gap'), side: at('side'), centre: at('centre') }
}

interface LogoProps {
  size?: number
  variant?: LogoVariant
  className?: string
  /** Drop the glow the large sunset disc carries. */
  flat?: boolean
}

export function Logo({ size = 32, variant = 'sunset', className, flat = false }: LogoProps) {
  const { bar, gap, side, centre } = logoGeometry(size)

  const disc: CSSProperties = { width: size, height: size, gap }
  let barColor = '#FFFFFF'
  let centreColor = barColor

  if (variant === 'sunset') {
    disc.background = 'linear-gradient(135deg, #FF8A5B 0%, #FF4FA3 60%, #7A4BFF 100%)'
    if (!flat && size >= 96) disc.boxShadow = '0 20px 50px rgba(255, 79, 163, 0.35)'
  } else if (variant === 'ink') {
    disc.background = '#1B1730'
    centreColor = '#FF4FA3'
  } else if (variant === 'outline') {
    disc.border = `${Math.max(1, size * 0.05)}px solid #F3EEF6`
    barColor = '#F3EEF6'
    centreColor = barColor
  } else {
    disc.background = '#FFFFFF'
    barColor = '#B8336E'
    centreColor = barColor
  }

  const barStyle = (height: number, color: string): CSSProperties => ({
    width: bar,
    height,
    borderRadius: 999,
    background: color,
  })

  return (
    <span
      aria-hidden="true"
      className={`inline-flex shrink-0 items-center justify-center rounded-full ${className ?? ''}`}
      style={disc}
    >
      <span style={barStyle(side, barColor)} />
      <span style={barStyle(centre, centreColor)} />
      <span style={barStyle(side, barColor)} />
    </span>
  )
}

/** Mark plus the wordmark: Schibsted Grotesk 700, -0.045em, lowercase after the S. */
/** The Brand sheet sets the wordmark at -0.045em (64 px); the app's Home at 32 px is -0.04em and at 28 px -0.035em. */
export function wordmarkTracking(size: number): string {
  if (size >= 56) return '-0.045em'
  if (size >= 32) return '-0.04em'
  return '-0.035em'
}

export function Wordmark({ size = 32, variant = 'sunset', className }: LogoProps) {
  return (
    <span className={`inline-flex items-center ${className ?? ''}`} style={{ gap: size * 0.375 }}>
      <Logo size={size} variant={variant} flat />
      <span
        className="font-sans font-bold leading-none text-fg"
        style={{ fontSize: size, letterSpacing: wordmarkTracking(size) }}
      >
        Skjald
      </span>
    </span>
  )
}
