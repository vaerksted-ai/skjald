'use client'

import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import {
  applyThemeClass,
  normalizeTheme,
  resolveTheme,
  THEME_STORAGE_KEY,
  type ResolvedTheme,
  type ThemePreference,
} from '@/lib/theme'

interface ThemeContextValue {
  /** What the user chose: system, dark or light. */
  preference: ThemePreference
  /** What is on screen right now. */
  theme: ResolvedTheme
  setPreference: (next: ThemePreference) => void
}

const ThemeContext = createContext<ThemeContextValue>({
  preference: 'system',
  theme: 'dark',
  setPreference: () => {},
})

export const useTheme = () => useContext(ThemeContext)

function readCached(): ThemePreference {
  try {
    return normalizeTheme(localStorage.getItem(THEME_STORAGE_KEY))
  } catch {
    return 'system'
  }
}

function systemPrefersLight() {
  return typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-color-scheme: light)').matches
}

/**
 * Puts `dark` or `light` on <html>. The core owns the saved choice (`theme` preference);
 * localStorage is only a cache for the pre-paint script, and the class the boot script
 * already set is corrected here once the core answers.
 */
export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [preference, setPreferenceState] = useState<ThemePreference>(readCached)
  const [light, setLight] = useState(systemPrefersLight)

  useEffect(() => {
    const query = window.matchMedia?.('(prefers-color-scheme: light)')
    if (!query) return
    const onChange = () => setLight(query.matches)
    query.addEventListener('change', onChange)
    return () => query.removeEventListener('change', onChange)
  }, [])

  useEffect(() => {
    let cancelled = false
    invoke<string>('get_theme_preference')
      .then((value) => {
        if (!cancelled) setPreferenceState(normalizeTheme(value))
      })
      .catch(() => {})
    const unlisten = listen<string>('theme-changed', (event) => setPreferenceState(normalizeTheme(event.payload)))
    return () => {
      cancelled = true
      unlisten.then((fn) => fn()).catch(() => {})
    }
  }, [])

  const theme = resolveTheme(preference, light)

  useEffect(() => {
    applyThemeClass(theme)
    try {
      localStorage.setItem(THEME_STORAGE_KEY, preference)
    } catch {
      // Private mode or blocked storage: the core still has the choice.
    }
  }, [theme, preference])

  const setPreference = useCallback((next: ThemePreference) => {
    setPreferenceState(next)
    invoke('set_theme_preference', { theme: next }).catch(() => {})
  }, [])

  const value = useMemo(() => ({ preference, theme, setPreference }), [preference, theme, setPreference])
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>
}
