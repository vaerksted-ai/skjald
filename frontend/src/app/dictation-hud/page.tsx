'use client'

import { useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { Mic, X } from 'lucide-react'

type HudState = 'idle' | 'listening' | 'listening-handsfree' | 'transcribing'

interface DictationAudioLevel {
  rms: number
  peak: number
}

interface TranscriptLanguagePreferences {
  default_language: string
  quick_select_languages: string[]
}

// Fixed per-bar weights give the live level meter an equalizer-like shape
// (taller in the middle) instead of a flat block, while every bar still
// reflects the *current* amplitude rather than a scrolling history.
const BAR_WEIGHTS = [0.6, 1, 1, 0.6]

function emptyLevels(): number[] {
  return Array(BAR_WEIGHTS.length).fill(0)
}

export default function DictationHudPage() {
  const [state, setState] = useState<HudState>('idle')
  const [levels, setLevels] = useState<number[]>(emptyLevels)
  // Tracks the displayed amplitude across `dictation-audio-level` events (~10/s) so the
  // meter can rise instantly but fall gradually instead of chasing every dip 1:1.
  const displayedAmplitudeRef = useRef(0)

  const isListening = state === 'listening' || state === 'listening-handsfree'
  const isIdleBranch = state === 'idle'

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
      displayedAmplitudeRef.current = 0
      setLevels(emptyLevels())
      return
    }

    const unlisten = listen<DictationAudioLevel>('dictation-audio-level', (event) => {
      // sqrt curve boosts quiet speech (which sits low in the 0-1 range) far more than
      // loud speech, so the meter visibly reacts to normal talking volume, not just shouting.
      const rawAmplitude = Math.min(1, Math.max(event.payload.peak, event.payload.rms * 1.6))
      const target = Math.sqrt(rawAmplitude)
      // Fast attack, slow release: jump straight up to a louder level, but only ease
      // partway toward a quieter one each ~100ms tick, so bars don't flicker down
      // between syllables.
      const amplitude =
        target >= displayedAmplitudeRef.current
          ? target
          : displayedAmplitudeRef.current + (target - displayedAmplitudeRef.current) * 0.35
      displayedAmplitudeRef.current = amplitude
      setLevels(BAR_WEIGHTS.map((weight) => amplitude * weight))
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [isListening])

  // The `/dictation-hud` route is excluded from `ConfigProvider`/`MainAppShell` (it's a
  // separate always-on-top window, not part of the main app's React tree), so it can't
  // read `useConfig()` - load the default language from the shared Language settings
  // (`transcript_language_preferences`) ourselves and push it to the Rust runtime at
  // startup and whenever it changes there. The HUD no longer has a language picker, so
  // Settings > Language is the only place dictation's language is chosen.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const prefs = await invoke<TranscriptLanguagePreferences>('get_transcript_language_preferences')
        if (cancelled) return
        void invoke('set_dictation_language', { language: prefs.default_language })
      } catch (error) {
        console.error('Failed to load dictation language preferences:', error)
      }
    })()

    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<string>('transcript-default-language-changed', (event) => {
      void invoke('set_dictation_language', { language: event.payload })
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // The native HUD window is click-through by default on Windows (see hud.rs's
  // `enable_click_through`) - only the actual visible content here re-enables hit-testing,
  // and only while the cursor is over it, since the rest of the window is invisible padding
  // that would otherwise block clicks to whatever app is behind it. Report this element's
  // live bounding box so the Rust-side cursor watcher knows what region that is. Only the
  // dictation pill is visible content; while idle nothing is drawn, so an empty rect is
  // reported and the watcher leaves the window click-through.
  const hotRef = useRef<HTMLDivElement | null>(null)

  const handlePointerLeave = () => {
    void invoke('set_dictation_hud_passthrough', { passthrough: true })
  }

  useEffect(() => {
    const node = hotRef.current
    if (!node) {
      void invoke('set_dictation_hud_hot_rect', { x: 0, y: 0, width: 0, height: 0 })
      return
    }

    const reportRect = () => {
      const rect = node.getBoundingClientRect()
      void invoke('set_dictation_hud_hot_rect', {
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      })
    }

    reportRect()
    const observer = new ResizeObserver(reportRect)
    observer.observe(node)

    // `state` swaps which DOM node is mounted here (nothing vs. pill) rather than
    // moving the cursor off one - the browser never fires a native `mouseleave` for an
    // element unmounted out from under a stationary cursor (e.g. right after clicking
    // Stop), so click-through would otherwise stay disabled for the whole,
    // mostly-invisible window until the next incidental mouse move. Force it back on
    // across every identity change; the watcher re-disables it within one 30ms tick if
    // the cursor is still over the newly-mounted hot rect.
    return () => {
      observer.disconnect()
      handlePointerLeave()
    }
  }, [isIdleBranch])

  const handleStop = (event: React.MouseEvent) => {
    event.stopPropagation()
    void invoke('stop_dictation_from_hud')
  }

  return (
    // `pointer-events-none` here keeps the large transparent window from swallowing clicks
    // meant for whatever's on-screen behind it; only the pill re-enables it below.
    <div className="pointer-events-none flex h-screen w-screen items-end justify-center bg-transparent">
      {state !== 'idle' && (
        <div
          ref={hotRef}
          onClick={isListening ? handleStop : undefined}
          onMouseLeave={handlePointerLeave}
          className={`pointer-events-auto flex items-center rounded-full bg-primary/80 px-2 py-2 text-primary-foreground shadow-lg transition-all duration-200 ease-out ${
            isListening ? 'cursor-pointer hover:bg-primary/90' : ''
          }`}
        >
          <div className="flex items-center gap-1.5">
            {state === 'transcribing' ? (
              <>
                <span className="h-2.5 w-2.5 animate-pulse rounded-full bg-primary-foreground" />
                <span className="whitespace-nowrap text-sm font-medium">Transcribing…</span>
              </>
            ) : (
              <>
                <Mic className="h-4 w-4 shrink-0 text-primary-foreground" />
                <div className="flex h-5 items-end gap-1">
                  {levels.map((level, i) => (
                    <span
                      key={i}
                      className="w-1 rounded-full bg-primary-foreground transition-[height] duration-75 ease-out"
                      style={{ height: `${Math.max(2, Math.round(level * 20))}px` }}
                    />
                  ))}
                </div>
                {state === 'listening-handsfree' && (
                  <span className="whitespace-nowrap text-sm font-medium">Hands-free</span>
                )}
                <button
                  type="button"
                  onClick={handleStop}
                  aria-label="Stop dictation"
                  className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-primary-foreground/70 transition-colors hover:bg-primary-foreground/20 hover:text-primary-foreground"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  )
}
