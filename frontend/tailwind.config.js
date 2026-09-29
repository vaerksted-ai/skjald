/** @type {import('tailwindcss').Config} */
module.exports = {
    darkMode: ['class'],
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
  ],
  theme: {
  	extend: {
  		fontFamily: {
  			sans: [
  				'var(--font-schibsted-grotesk)'
  			],
  			mono: [
  				'var(--font-jetbrains-mono)'
  			],
  			serif: [
  				'var(--font-newsreader)'
  			]
  		},
  		colors: {
  			// Skjald v2 tokens (light/dark pairs live in globals.css). `accent` is the
  			// shared shadcn accent, whose values are the v2 accent pair.
  			surface: {
  				DEFAULT: 'rgb(var(--surface) / <alpha-value>)',
  				raised: 'rgb(var(--surface-raised) / <alpha-value>)'
  			},
  			ink: {
  				DEFAULT: 'rgb(var(--ink) / <alpha-value>)',
  				secondary: 'rgb(var(--ink-secondary) / <alpha-value>)',
  				muted: 'rgb(var(--ink-muted) / <alpha-value>)'
  			},
  			hairline: 'rgb(var(--hairline) / <alpha-value>)',
  			lift: 'rgb(var(--lift) / <alpha-value>)',
  			record: 'rgb(var(--record) / <alpha-value>)',
  			background: 'hsl(var(--background))',
  			foreground: 'hsl(var(--foreground))',
  			border: 'hsl(var(--border))',
  			input: 'hsl(var(--input))',
  			ring: 'hsl(var(--ring))',
  			primary: {
  				DEFAULT: 'hsl(var(--primary))',
  				foreground: 'hsl(var(--primary-foreground))'
  			},
  			secondary: {
  				DEFAULT: 'hsl(var(--secondary))',
  				foreground: 'hsl(var(--secondary-foreground))'
  			},
  			tertiary: '#64748b',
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
  				DEFAULT: 'hsl(var(--accent))',
  				foreground: 'hsl(var(--accent-foreground))'
  			},
  			destructive: {
  				DEFAULT: 'hsl(var(--destructive))',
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
  			eyebrow: ['11px', { letterSpacing: '0.14em' }],
  			meta: ['11.5px', { letterSpacing: '0.06em' }],
  			'row-title': ['16.5px', { letterSpacing: '-0.01em', fontWeight: '600' }],
  			'page-title': ['21px', { letterSpacing: '-0.025em', fontWeight: '700' }],
  			'session-title': ['27px', { letterSpacing: '-0.03em', fontWeight: '700' }],
  			onboarding: ['34px', { letterSpacing: '-0.03em', fontWeight: '700' }],
  			timer: ['64px', { fontWeight: '600' }]
  		},
  		boxShadow: {
  			'button-primary': '0 10px 26px rgba(17,17,16,0.22), inset 0 1px 0 rgba(255,255,255,0.24)',
  			pill: '0 10px 26px rgba(17,17,16,0.22)',
  			sheet: '0 -20px 60px rgba(17,17,16,0.22)',
  			'row-selected': '0 2px 8px rgba(17,17,16,0.08)'
  		},
  		transitionTimingFunction: {
  			sheet: 'cubic-bezier(.2,.8,.2,1)'
  		},
  		backgroundColor: {
  			glass: 'var(--glass)',
  			'glass-sheet': 'var(--glass-sheet)',
  			scrim: 'var(--scrim)'
  		},
  		borderColor: {
  			'glass-edge': 'var(--glass-edge)'
  		},
  		borderRadius: {
  			badge: '5px',
  			icon: '10px',
  			field: '14px',
  			card: '16px',
  			dialog: '24px',
  			sheet: '34px',
  			lg: 'var(--radius)',
  			md: 'calc(var(--radius) - 2px)',
  			sm: 'calc(var(--radius) - 4px)'
  		},
  		keyframes: {
  			// Prototype keyframes (Skjald iOS v2): recording dot, page rise. The waveform's
  			// `wv` lives in globals.css because its bars set their animation inline.
  			blip: {
  				'0%, 100%': { opacity: '1' },
  				'50%': { opacity: '0.25' }
  			},
  			rise: {
  				from: { opacity: '0', transform: 'translateY(8px)' },
  				to: { opacity: '1', transform: 'none' }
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
  			rise: 'rise .3s ease',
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