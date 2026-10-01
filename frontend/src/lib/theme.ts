export type ThemePreference = 'system' | 'dark' | 'light'
export type ResolvedTheme = 'dark' | 'light'

/** localStorage key holding the last choice, so the first paint needs no round trip. */
export const THEME_STORAGE_KEY = 'skjald.theme'

export function normalizeTheme(value: unknown): ThemePreference {
  return value === 'light' || value === 'dark' ? value : 'system'
}

/** Dark is the design's default look; "system" only follows an explicit light OS setting. */
export function resolveTheme(pref: ThemePreference, systemPrefersLight: boolean): ResolvedTheme {
  if (pref === 'system') return systemPrefersLight ? 'light' : 'dark'
  return pref
}

/**
 * Runs in <head> before first paint (see app/layout.tsx), so it must stay a standalone
 * string with no imports. Mirrors resolveTheme and applyThemeClass.
 */
export const THEME_BOOT_SCRIPT = `(function(){try{var p=localStorage.getItem('${THEME_STORAGE_KEY}');var l=p==='light'||(p!=='dark'&&window.matchMedia&&window.matchMedia('(prefers-color-scheme: light)').matches);var c=document.documentElement.classList;c.remove('dark','light');c.add(l?'light':'dark');}catch(e){document.documentElement.classList.add('dark');}})();`

export function applyThemeClass(theme: ResolvedTheme, root: HTMLElement = document.documentElement) {
  root.classList.remove('dark', 'light')
  root.classList.add(theme)
}
