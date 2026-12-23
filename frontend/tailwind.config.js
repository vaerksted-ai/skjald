const defaultTheme = require('tailwindcss/defaultTheme');

// Dynamic Type scales the root font-size (lib/dynamicType.ts), which would also scale every rem
// length. Spacing and sizes (p-4, h-11, gap-2, w-72 ...) are therefore px, so only text grows and
// layout does not balloon. At the default 16px root every value is identical to Tailwind's rem scale.
const pxSpacing = Object.fromEntries(
  Object.entries(defaultTheme.spacing).map(([k, v]) => [
    k,
    /rem$/.test(v) ? `${parseFloat(v) * 16}px` : v,
  ]),
);

/** @type {import('tailwindcss').Config} */
module.exports = {
    darkMode: ['class'],
    // hover: only where a pointer can hover, so a tap on a phone never leaves a row stuck highlighted.
    future: { hoverOnlyWhenSupported: true },
    content: [
    './src/pages/**/*.{js,ts,jsx,tsx,mdx}',
    './src/components/**/*.{js,ts,jsx,tsx,mdx}',
    './src/app/**/*.{js,ts,jsx,tsx,mdx}',
  ],
  safelist: [
    // BlockNote renders these classes at runtime (never appear as literal
    // strings in our .tsx source), so Tailwind's content scanner can't see
    // them as "used" and silently purges any @layer rule that targets them.
    // (Pattern-based safelisting doesn't cover hand-written selectors like
    // these -- only literal safelist entries reliably keep them.)
    'bn-container',
    'bn-editor',
    'bn-shadcn',
    'bn-block',
    'bn-block-content',
    'bn-block-outer',
    'bn-default-styles',
    'ProseMirror',
    // Added to <html> by the Dynamic Type boot script (lib/dynamicType.ts), never in source.
    'dynamic-type',
    'dt-large',
  ],
  theme: {
    spacing: pxSpacing,
  	extend: {
  		fontFamily: {
  			sans: [
  				'var(--font-schibsted-grotesk)'
  			],
  			mono: [
  				'var(--font-jetbrains-mono)'
  			],
  			serif: [
  				'var(--font-source-serif)'
  			]
  		},
  		colors: {
  			// Skjald v5 tokens (values in globals.css). The v4 names below are aliases onto
  			// the v5 palette; `accent` is the shadcn accent and resolves to cyan. README
  			// names are added for new code: page, fg, lede, dim, dimmer, pink, cyan.
  			// Pure white text on the sunset gradients (the palette test bans text-white).
  			'on-sunset': '#FFFFFF',
  			page: 'rgb(var(--page) / <alpha-value>)',
  			fg: 'rgb(var(--fg) / <alpha-value>)',
  			lede: 'rgb(var(--lede) / <alpha-value>)',
  			dim: 'rgb(var(--dim) / <alpha-value>)',
  			dimmer: 'rgb(var(--dimmer) / <alpha-value>)',
  			pink: 'rgb(var(--pink) / <alpha-value>)',
  			// A pink fill that carries white text (destructive buttons): #BE2873 in both
  			// themes, 5.61:1. `pink` itself is 3.04:1 against white in dark.
  			'pink-solid': 'rgb(var(--pink-solid) / <alpha-value>)',
  			cyan: 'rgb(var(--cyan) / <alpha-value>)',
  			rule: 'var(--rule)',
  			'seg-on': 'var(--seg-on)',
  			track: 'var(--track)',
  			sheen: 'var(--sheen)',
  			hover: 'var(--hover)',
  			paper: 'rgb(var(--paper) / <alpha-value>)',
  			surface: {
  				DEFAULT: 'rgb(var(--surface) / <alpha-value>)',
  				'2': 'rgb(var(--surface-2) / <alpha-value>)'
  			},
  			ink: {
  				DEFAULT: 'rgb(var(--ink) / <alpha-value>)',
  				hover: 'rgb(var(--ink-hover) / <alpha-value>)',
  				deep: 'rgb(var(--ink-deep) / <alpha-value>)',
  				secondary: 'rgb(var(--ink-secondary) / <alpha-value>)',
  				muted: 'rgb(var(--ink-muted) / <alpha-value>)',
  				disabled: 'rgb(var(--ink-disabled) / <alpha-value>)',
  				faint: 'rgb(var(--ink-faint) / <alpha-value>)'
  			},
  			hairline: 'rgb(var(--hairline) / <alpha-value>)',
  			'line-strong': 'rgb(var(--line-strong) / <alpha-value>)',
  			'line-stronger': 'rgb(var(--line-stronger) / <alpha-value>)',
  			'accent-hover': 'rgb(var(--accent-hover) / <alpha-value>)',
  			'accent-soft': 'rgb(var(--accent-rgb) / 0.08)',
  			signal: 'rgb(var(--signal) / <alpha-value>)',
  			lift: 'rgb(var(--lift) / <alpha-value>)',
  			background: 'hsl(var(--background))',
  			foreground: 'hsl(var(--foreground))',
  			border: 'hsl(var(--border))',
  			input: 'hsl(var(--input))',
  			ring: 'hsl(var(--ring))',
  			primary: {
  				DEFAULT: 'hsl(var(--primary) / <alpha-value>)',
  				foreground: 'hsl(var(--primary-foreground))'
  			},
  			secondary: {
  				DEFAULT: 'hsl(var(--secondary))',
  				foreground: 'hsl(var(--secondary-foreground))'
  			},
  			  			card: {
  				DEFAULT: 'hsl(var(--card))',
  				foreground: 'hsl(var(--card-foreground))'
  			},
  			popover: {
  				DEFAULT: 'hsl(var(--popover))',
  				foreground: 'hsl(var(--popover-foreground))'
  			},
  			muted: {
  				DEFAULT: 'hsl(var(--muted))',
  				foreground: 'hsl(var(--muted-foreground))'
  			},
  			accent: {
  				DEFAULT: 'hsl(var(--accent) / <alpha-value>)',
  				foreground: 'hsl(var(--accent-foreground))'
  			},
  			destructive: {
  				DEFAULT: 'hsl(var(--destructive) / <alpha-value>)',
  				foreground: 'hsl(var(--destructive-foreground))'
  			},
  			success: {
  				DEFAULT: 'hsl(var(--success))',
  				foreground: 'hsl(var(--success-foreground))'
  			},
  			warning: {
  				DEFAULT: 'hsl(var(--warning))',
  				foreground: 'hsl(var(--warning-foreground))'
  			},
  			chart: {
  				'1': 'hsl(var(--chart-1))',
  				'2': 'hsl(var(--chart-2))',
  				'3': 'hsl(var(--chart-3))',
  				'4': 'hsl(var(--chart-4))',
  				'5': 'hsl(var(--chart-5))'
  			}
  		},
  		fontSize: {
  			// README "Typography". Eyebrow is mono, UPPERCASE (apply `uppercase font-mono`).
  			eyebrow: ['0.75rem', { letterSpacing: '0.14em' }],
  			meta: ['0.75rem', { letterSpacing: '0.06em' }],
  			'row-title': ['1rem', { letterSpacing: '-0.01em', fontWeight: '600' }],
  			'row-title-sm': ['0.9062rem', { letterSpacing: '-0.01em', fontWeight: '600' }],
  			'page-title': ['1.875rem', { letterSpacing: '-0.025em', fontWeight: '700' }],
  			'session-title': ['2.125rem', { letterSpacing: '-0.032em', lineHeight: '1.1', fontWeight: '700' }],
  			'session-title-phone': ['1.75rem', { letterSpacing: '-0.032em', lineHeight: '1.1', fontWeight: '700' }],
  			'dialog-title': ['1.4375rem', { letterSpacing: '-0.03em', fontWeight: '700' }],
  			'dialog-title-lg': ['1.75rem', { letterSpacing: '-0.03em', fontWeight: '700' }],
  			onboarding: ['3.25rem', { letterSpacing: '-0.04em', fontWeight: '700' }],
  			'onboarding-phone': ['2.25rem', { letterSpacing: '-0.04em', fontWeight: '700' }],
  			outcome: ['1.3125rem', { lineHeight: '1.5', fontWeight: '400' }],
  			announcement: ['1.375rem', { lineHeight: '1.4' }],
  			timer: ['5rem', { fontWeight: '600' }],
  			'timer-phone': ['3.75rem', { fontWeight: '600' }]
  		},
  		boxShadow: {
  			'button-primary': '0 14px 34px rgba(255,79,163,0.3), inset 0 1px 0 rgba(255,255,255,0.24)',
  			pill: '0 10px 30px rgba(255,79,163,0.35)',
  			sheet: '0 -20px 60px var(--shadow)',
  			'row-selected': '0 2px 8px var(--shadow)',
  			glass: 'var(--glass-shadow)'
  		},
  		transitionTimingFunction: {
  			sheet: 'cubic-bezier(.2,.8,.2,1)'
  		},
  		backgroundColor: {
  			glass: 'var(--glass)',
  			'glass-sheet': 'var(--glass-sheet)',
  			scrim: 'var(--scrim)',
  			'glass-fill': 'var(--glass)'
  		},
  		backgroundImage: {
  			sunset: 'var(--sunset)',
  			'sunset-deep': 'var(--sunset-deep)'
  		},
  		borderColor: {
  			'glass-edge': 'var(--glass-edge)'
  		},
  		borderRadius: {
  			// README "Radius": 999 pills/glass/chips, 22 dialogs + iPad sidebar, 24 phone
  			// sheet top corners, 16 cards + settings groups, 12-14 buttons/inputs, 9-11 small.
  			badge: '5px',
  			icon: '10px',
  			button: '12px',
  			field: '14px',
  			card: '18px',
  			'card-lg': '22px',
  			dialog: '22px',
  			panel: '22px',
  			sheet: '30px',
  			lg: 'var(--radius)',
  			md: 'calc(var(--radius) - 2px)',
  			sm: 'calc(var(--radius) - 4px)'
  		},
  		keyframes: {
  			// README "Motion". The waveform's `wv` lives in globals.css because its bars
  			// set their animation inline.
  			blip: {
  				'0%, 100%': { opacity: '1' },
  				'50%': { opacity: '0.25' }
  			},
  			fade: {
  				from: { opacity: '0' },
  				to: { opacity: '1' }
  			},
  			rise: {
  				from: { opacity: '0', transform: 'translateY(14px)' },
  				to: { opacity: '1', transform: 'none' }
  			},
  			slidein: {
  				from: { opacity: '0', transform: 'translateX(24px)' },
  				to: { opacity: '1', transform: 'none' }
  			},
  			spinner: {
  				to: { transform: 'rotate(360deg)' }
  			},
  			// Vice prototype (README section 2). Also declared in globals.css for inline use.
  			sheet: {
  				from: { transform: 'translateY(100%)' },
  				to: { transform: 'none' }
  			},
  			crt: {
  				'0%': { transform: 'scaleY(0.006) scaleX(1.08)', opacity: '0.7' },
  				'45%': { transform: 'scaleY(1.02) scaleX(1.01)', opacity: '1' },
  				'100%': { transform: 'none' }
  			},
  			scan: {
  				from: { top: '-12%', opacity: '0.9' },
  				to: { top: '112%', opacity: '0' }
  			},
  			ripple: {
  				from: { transform: 'scale(0.3)', opacity: '0.95' },
  				to: { transform: 'scale(3)', opacity: '0' }
  			},
  			tracking: {
  				from: { top: '-8%' },
  				to: { top: '108%' }
  			},
  			'accordion-down': {
  				from: {
  					height: '0'
  				},
  				to: {
  					height: 'var(--radix-accordion-content-height)'
  				}
  			},
  			'accordion-up': {
  				from: {
  					height: 'var(--radix-accordion-content-height)'
  				},
  				to: {
  					height: '0'
  				}
  			}
  		},
  		animation: {
  			blip: 'blip 1.6s ease-in-out infinite',
  			fade: 'fade .25s ease',
  			rise: 'rise .25s ease',
  			slidein: 'slidein .22s ease',
  			spinner: 'spinner .8s linear infinite',
  			sheet: 'sheet .3s cubic-bezier(.2,.8,.2,1)',
  			crt: 'crt .55s cubic-bezier(.2,.8,.2,1)',
  			scan: 'scan .8s ease-out .25s both',
  			ripple: 'ripple .9s ease-out both',
  			tracking: 'tracking 2.4s linear infinite',
  			'spin-reel': 'spinner 2.6s linear infinite',
  			'accordion-down': 'accordion-down 0.2s ease-out',
  			'accordion-up': 'accordion-up 0.2s ease-out'
  		}
  	}
  },
  plugins: [
    require("tailwindcss-animate"),
    require("@tailwindcss/typography"),
    require("@tailwindcss/container-queries"),
  ],
}