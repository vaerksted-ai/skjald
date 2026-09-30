import type { CSSProperties } from 'react'

/**
 * The Skjald mark: three white bars on a disc (design_handoff_skjald_v5, Skjald Brand).
 * Proportions are of the disc: gap 7.5 %, bar width 8.3 %, side bars 31 %, centre 52.5 %.
 * `sunset` is the default disc; `ink` is the light-theme disc (dark disc, pink centre bar);
 * `outline` is the print variant; `on-sunset` is a white disc with pink bars for use on
 * the sunset-deep ground.
 */
export type LogoVariant = 'sunset' | 'ink' | 'outline' | 'on-sunset'

interface LogoProps {
  size?: number
  variant?: LogoVariant
  className?: string
  /** Drop the glow the large sunset disc carries. */
  flat?: boolean
}

export function Logo({ size = 32, variant = 'sunset', className, flat = false }: LogoProps) {
  const bar = size * 0.083
  const gap = size * 0.075
  const side = size * 0.31
  const centre = size * 0.525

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
export function Wordmark({ size = 32, variant = 'sunset', className }: LogoProps) {
  return (
    <span className={`inline-flex items-center ${className ?? ''}`} style={{ gap: size * 0.375 }}>
      <Logo size={size} variant={variant} flat />
      <span
        className="font-sans font-bold leading-none text-fg"
        style={{ fontSize: size, letterSpacing: '-0.045em' }}
      >
        Skjald
      </span>
    </span>
  )
}
