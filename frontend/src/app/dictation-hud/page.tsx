'use client'

import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { Check, Globe, Mic, X } from 'lucide-react'
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection'

type HudState = 'idle' | 'listening' | 'listening-handsfree' | 'transcribing'

interface DictationAudioLevel {
  rms: number
  peak: number
}

interface DictationPreferences {
  default_language: string
  quick_select_languages: string[]
}

const DICTATION_LANGUAGE_STORAGE_KEY = 'dictationLanguage'

// Rolling window of recent amplitude samples rendered as the HUD's live waveform.
// `dictation-audio-level` is throttled to ~10/s on the Rust side, so this covers ~0.8s.
const WAVEFORM_BARS = 8

function emptyLevels(): number[] {
  return Array(WAVEFORM_BARS).fill(0)
}

function languageName(code: string): string {
  return WHISPER_LANGUAGES.find((lang) => lang.code === code)?.name || code
}

export default function DictationHudPage() {
  const [state, setState] = useState<HudState>('idle')
  const [levels, setLevels] = useState<number[]>(emptyLevels)
  const [hovered, setHovered] = useState(false)
  const [pickerOpen, setPickerOpen] = useState(false)
  const [dictationLanguage, setDictationLanguage] = useState('en')
  const [quickSelectLanguages, setQuickSelectLanguages] = useState<string[]>([])

  const isListening = state === 'listening' || state === 'listening-handsfree'
  const pickerOptions = [
    { code: 'auto', name: 'Auto-detect' },
    ...quickSelectLanguages.map((code) => ({ code, name: languageName(code) })),
  ]

  useEffect(() => {
    const unlisten = listen<HudState>('dictation-hud-state', (event) => {
      setState(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // Only listen for audio levels while actually listening, and reset the waveform
  // whenever we leave that state so it doesn't show stale bars during transcribing/idle.
  useEffect(() => {
    if (!isListening) {
      setLevels(emptyLevels())
      return
    }

    const unlisten = listen<DictationAudioLevel>('dictation-audio-level', (event) => {
      const amplitude = Math.min(1, Math.max(event.payload.peak, event.payload.rms * 1.6))
      setLevels((prev) => [...prev.slice(1), amplitude])
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [isListening])

  // The `/dictation-hud` route is excluded from `ConfigProvider`/`MainAppShell` (it's a
  // separate always-on-top window, not part of the main app's React tree), so it can't
  // read `useConfig()` - load the quick-select list and the last-picked language
  // ourselves, then push that language to the Rust runtime once at startup.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const prefs = await invoke<DictationPreferences>('get_dictation_preferences')
        if (cancelled) return
        setQuickSelectLanguages(prefs.quick_select_languages)

        const stored = window.localStorage.getItem(DICTATION_LANGUAGE_STORAGE_KEY)
        const language = stored || prefs.default_language
        setDictationLanguage(language)
        void invoke('set_dictation_language', { language })
      } catch (error) {
        console.error('Failed to load dictation language preferences:', error)
      }
    })()

    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<string>('dictation-language-changed', (event) => {
      setDictationLanguage(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // Grows/shrinks the OS window to make room for the picker - see
  // `set_dictation_hud_picker_open` in hud.rs for the anchored-upward resize logic.
  useEffect(() => {
    void invoke('set_dictation_hud_picker_open', {
      open: pickerOpen,
      languageCount: pickerOptions.length,
    })
  }, [pickerOpen, pickerOptions.length])

  const handleStart = () => {
    if (state !== 'idle') return
    void invoke('start_dictation_from_hud')
  }

  const handleStop = (event: React.MouseEvent) => {
    event.stopPropagation()
    void invoke('stop_dictation_from_hud')
  }

  const handleSelectLanguage = (code: string) => {
    setDictationLanguage(code)
    window.localStorage.setItem(DICTATION_LANGUAGE_STORAGE_KEY, code)
    void invoke('set_dictation_language', { language: code })
    setPickerOpen(false)
  }

  return (
    <div className="flex h-screen w-screen items-end justify-center bg-transparent">
      {state === 'idle' ? (
        // A small padded wrapper (not the whole window) carries the hover handlers, so
        // only the area right around the visible bar/button - and, once hovered, the
        // language picker stacked above it - is hoverable, not the full, much larger
        // transparent window behind it. The picker is a normal (non-absolute) flow
        // child stacked above the bar so the wrapper's own bounding box grows to
        // include it; that keeps hover continuous between the bar and the picker
        // and lets the bottom-anchored `items-end` on the outer container carry the
        // "grows upward" effect, matching the window resize in `set_dictation_hud_picker_open`.
        <div
          className="inline-flex flex-col items-center gap-1.5 p-1.5"
          onMouseEnter={() => setHovered(true)}
          onMouseLeave={() => {
            setHovered(false)
            setPickerOpen(false)
          }}
        >
          {pickerOpen && (
            <div className="flex flex-col items-stretch gap-1.5">
              {pickerOptions.map((option) => (
                <button
                  key={option.code}
                  type="button"
                  onClick={() => handleSelectLanguage(option.code)}
                  className="flex items-center justify-between gap-3 whitespace-nowrap rounded-full bg-black/80 px-3 py-1.5 text-xs font-medium text-white shadow-lg transition-colors hover:bg-black/90"
                >
                  <span>{option.name}</span>
                  {dictationLanguage === option.code && <Check className="h-3 w-3 shrink-0" />}
                </button>
              ))}
            </div>
          )}

          <div className="flex items-center gap-1.5">
            {hovered && (
              <button
                type="button"
                onClick={(event) => {
                  event.stopPropagation()
                  setPickerOpen((open) => !open)
                }}
                aria-label="Change dictation language"
                aria-expanded={pickerOpen}
                className="flex h-7 w-7 items-center justify-center rounded-full bg-black/80 text-white shadow-lg transition-colors hover:bg-black/90"
              >
                <Globe className="h-4 w-4" />
              </button>
            )}

            <button
              type="button"
              onClick={handleStart}
              aria-label="Start dictation"
              className={`flex items-center justify-center rounded-full text-white shadow-lg transition-all duration-200 ease-out ${
                hovered ? 'h-7 w-7 bg-black/80' : 'h-1.5 w-8 bg-black/40'
              }`}
            >
              <Mic
                className={`h-4 w-4 transition-opacity duration-150 ease-out ${
                  hovered ? 'opacity-100 delay-100' : 'opacity-0'
                }`}
              />
            </button>
          </div>
        </div>
      ) : (
        <div
          onClick={isListening ? handleStop : undefined}
          className={`flex items-center gap-1.5 rounded-full bg-black/80 px-2 py-2 text-white shadow-lg transition-all duration-200 ease-out ${
            isListening ? 'cursor-pointer hover:bg-black/90' : ''
          }`}
        >
          {state === 'transcribing' ? (
            <>
              <span className="h-2.5 w-2.5 animate-pulse rounded-full bg-blue-400" />
              <span className="whitespace-nowrap text-sm font-medium">Transcribing…</span>
            </>
          ) : (
            <>
              <Mic className="h-4 w-4 shrink-0 text-red-400" />
              <div className="flex h-5 items-end gap-0.5">
                {levels.map((level, i) => (
                  <span
                    key={i}
                    className="w-0.5 rounded-full bg-red-400 transition-[height] duration-75 ease-out"
                    style={{ height: `${Math.max(2, Math.round(level * 20))}px` }}
                  />
                ))}
              </div>
              <span className="whitespace-nowrap text-sm font-medium">
                {state === 'listening-handsfree' ? 'Hands-free' : 'Listening…'}
              </span>
              <button
                type="button"
                onClick={handleStop}
                aria-label="Stop dictation"
                className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-white/70 transition-colors hover:bg-white/20 hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </>
          )}
        </div>
      )}
    </div>
  )
}
