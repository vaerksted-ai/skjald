'use client'

import { useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { Bot, Check, CheckCircle2, Globe, Loader2, Mic, Video, X } from 'lucide-react'
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection'

type HudState = 'idle' | 'listening' | 'listening-handsfree' | 'transcribing'

// Experimental "Agent Command" HUD button - independent of dictation's `state` above
// (its own separate voice-capture pipeline, see agent_command::commands on the Rust
// side), so it's tracked as its own local state machine rather than folded into `state`.
type AgentState = 'idle' | 'listening' | 'transcribing' | 'proposing'

interface DictationAudioLevel {
  rms: number
  peak: number
}

interface DictationPreferences {
  default_language: string
  quick_select_languages: string[]
}

type MeetingState = 'recording' | 'finalizing' | 'complete' | null

const DICTATION_LANGUAGE_STORAGE_KEY = 'dictationLanguage'

// How long a meeting-state badge flashes on its own transition before collapsing to
// hover-only reveal (unless nothing else is keeping the HUD on screen - see `meetingPinned`).
const MEETING_BADGE_FLASH_MS = 4000
// How long the "complete" checkmark stays up before the badge clears entirely.
const MEETING_BADGE_COMPLETE_MS = 3000

// Fixed per-bar weights give the live level meter an equalizer-like shape
// (taller in the middle) instead of a flat block, while every bar still
// reflects the *current* amplitude rather than a scrolling history.
const BAR_WEIGHTS = [0.6, 1, 1, 0.6]

function emptyLevels(): number[] {
  return Array(BAR_WEIGHTS.length).fill(0)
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
  const [defaultLanguage, setDefaultLanguage] = useState('')
  const [quickSelectLanguages, setQuickSelectLanguages] = useState<string[]>([])
  const [meetingState, setMeetingState] = useState<MeetingState>(null)
  const [meetingFlashing, setMeetingFlashing] = useState(false)
  const [alwaysShowHud, setAlwaysShowHud] = useState(false)
  const [agentEnabled, setAgentEnabled] = useState(false)
  const [agentState, setAgentState] = useState<AgentState>('idle')
  // Tracks the displayed amplitude across `dictation-audio-level` events (~10/s) so the
  // meter can rise instantly but fall gradually instead of chasing every dip 1:1.
  const displayedAmplitudeRef = useRef(0)

  const isListening = state === 'listening' || state === 'listening-handsfree'
  const isIdleBranch = state === 'idle'
  // The default language is always offered alongside the quick-select list (deduplicated)
  // so a user who picks something else can still switch back to it from the HUD.
  const extraLanguageCodes = [defaultLanguage, ...quickSelectLanguages].filter(
    (code, index, all) => code && all.indexOf(code) === index
  )
  const pickerOptions = [
    { code: 'auto', name: 'Auto-detect' },
    ...extraLanguageCodes.map((code) => ({ code, name: languageName(code) })),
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
  // read `useConfig()` - load the quick-select list and the last-picked language
  // ourselves, then push that language to the Rust runtime once at startup.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const prefs = await invoke<DictationPreferences>('get_dictation_preferences')
        if (cancelled) return
        setDefaultLanguage(prefs.default_language)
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

  // The HUD window is created once at startup and only shown/hidden thereafter (see
  // hud.rs), so it never remounts to pick up quick-select changes made later in
  // Settings - listen for the live push from `set_dictation_quick_select_languages`.
  useEffect(() => {
    const unlisten = listen<string[]>('dictation-quick-select-languages-changed', (event) => {
      setQuickSelectLanguages(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<string>('dictation-default-language-changed', (event) => {
      setDefaultLanguage(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // `always_show_hud` lives in the separate `AppPreferences` struct (not the
  // `DictationPreferences` fetched above), and this window is never remounted, so fetch it
  // once at startup and then listen for live pushes (see `app_preferences::set_always_show_hud`)
  // in case it's toggled mid-meeting - it directly feeds `meetingPinned` below.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const prefs = await invoke<{ always_show_hud: boolean }>('get_app_preferences')
        if (!cancelled) setAlwaysShowHud(prefs.always_show_hud)
      } catch (error) {
        console.error('Failed to load app preferences:', error)
      }
    })()

    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<boolean>('always-show-hud-changed', (event) => {
      setAlwaysShowHud(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // Agent Command (Preview) is toggled from Settings > Beta while this window stays
  // mounted, so fetch its enabled flag once at startup and then listen for live pushes
  // (see `save_agent_command_config`) the same way `always-show-hud-changed` works above.
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const config = await invoke<{ enabled: boolean }>('get_agent_command_config')
        if (!cancelled) setAgentEnabled(config.enabled)
      } catch (error) {
        console.error('Failed to load agent command config:', error)
      }
    })()

    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<boolean>('agent-command-enabled-changed', (event) => {
      setAgentEnabled(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<AgentState>('agent-command-hud-state', (event) => {
      setAgentState(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  // Meeting recording is a separate, independent pipeline from dictation - these events are
  // global Tauri broadcasts already reaching every window, so no new backend plumbing is
  // needed to learn about meeting state here. Window *visibility* is a separate concern,
  // handled via `set_meeting_hud_active` (see hud.rs's `MEETING_WANTS_HUD`).
  useEffect(() => {
    const unlistenStarted = listen('recording-started', () => {
      setMeetingState('recording')
      void invoke('set_meeting_hud_active', { active: true })
    })
    // Fires at the start of the whole shutdown sequence (and again for later stages, which
    // we deliberately ignore here) - treat any progress event as "finalizing".
    const unlistenProgress = listen('recording-shutdown-progress', () => {
      setMeetingState('finalizing')
    })
    const unlistenStopped = listen('recording-stopped', () => {
      setMeetingState('complete')
    })

    return () => {
      unlistenStarted.then((fn) => fn())
      unlistenProgress.then((fn) => fn())
      unlistenStopped.then((fn) => fn())
    }
  }, [])

  // Every meeting-state transition flashes the badge briefly regardless of hover, then
  // collapses to hover-only reveal (see `meetingBadgeVisible` below). Keying this off
  // `meetingState` means a rapid stop->start cleanly cancels any stale timers via cleanup.
  useEffect(() => {
    if (meetingState === null) return

    setMeetingFlashing(true)
    const flashTimer = setTimeout(() => setMeetingFlashing(false), MEETING_BADGE_FLASH_MS)

    let completeTimer: ReturnType<typeof setTimeout> | undefined
    if (meetingState === 'complete') {
      completeTimer = setTimeout(() => {
        setMeetingState(null)
        void invoke('set_meeting_hud_active', { active: false })
      }, MEETING_BADGE_COMPLETE_MS)
    }

    return () => {
      clearTimeout(flashTimer)
      if (completeTimer) clearTimeout(completeTimer)
    }
  }, [meetingState])

  // "If the HUD is not there, show the icon always": when dictation is idle and "Always
  // show HUD" is off, nothing else keeps this window on screen, so hover-to-reveal is
  // impossible - pin the badge visible for the whole phase instead.
  const meetingPinned = meetingState !== null && state === 'idle' && !alwaysShowHud
  const meetingBadgeVisible = meetingState !== null && (meetingFlashing || meetingPinned || hovered)

  const meetingBadgeColor =
    meetingState === 'recording' ? 'bg-red-500' : meetingState === 'complete' ? 'bg-green-500' : 'bg-black/80'

  const meetingBadgeLabel =
    meetingState === 'recording'
      ? 'Meeting recording'
      : meetingState === 'complete'
        ? 'Meeting transcript ready'
        : 'Finalizing meeting transcript'

  const meetingBadge = meetingState && (
    <div
      aria-label={meetingBadgeLabel}
      className={`flex items-center justify-center overflow-hidden rounded-full shadow-lg transition-all duration-200 ease-out ${
        meetingBadgeVisible ? `h-7 w-7 ${meetingBadgeColor}` : 'h-0 w-0 bg-black/0'
      }`}
    >
      <span
        className={`flex items-center justify-center text-white transition-opacity duration-150 ease-out ${
          meetingBadgeVisible ? 'opacity-100 delay-100' : 'opacity-0'
        }`}
      >
        {meetingState === 'recording' && <Video className="h-4 w-4" />}
        {meetingState === 'finalizing' && <Loader2 className="h-4 w-4 animate-spin" />}
        {meetingState === 'complete' && <CheckCircle2 className="h-4 w-4" />}
      </span>
    </div>
  )

  // The native HUD window is click-through by default on Windows (see hud.rs's
  // `enable_click_through`) - only the actual visible content here re-enables hit-testing,
  // and only while the cursor is over it, since the rest of the window is invisible padding
  // that would otherwise block clicks to whatever app is behind it. Report this element's
  // live bounding box so the Rust-side cursor watcher knows what region that is; `state`
  // idle vs. not swaps which DOM node is mounted (bar/picker vs. pill), so the effect
  // reattaches its observer whenever that identity changes.
  const hotRef = useRef<HTMLDivElement | null>(null)

  const handlePointerLeave = () => {
    void invoke('set_dictation_hud_passthrough', { passthrough: true })
  }

  useEffect(() => {
    const node = hotRef.current
    if (!node) return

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

    // `state` swaps which DOM node is mounted here (bar/picker vs. pill) rather than
    // moving the cursor off one - the browser never fires a native `mouseleave` for an
    // element unmounted out from under a stationary cursor (e.g. right after clicking
    // Start/Stop), so click-through would otherwise stay disabled for the whole,
    // mostly-invisible window until the next incidental mouse move. Force it back on
    // across every identity change; the watcher re-disables it within one 30ms tick if
    // the cursor is still over the newly-mounted hot rect.
    return () => {
      observer.disconnect()
      handlePointerLeave()
    }
  }, [isIdleBranch])

  const handleStart = () => {
    if (state !== 'idle') return
    void invoke('start_dictation_from_hud')
  }

  const handleStop = (event: React.MouseEvent) => {
    event.stopPropagation()
    void invoke('stop_dictation_from_hud')
  }

  const handleAgentToggle = (event: React.MouseEvent) => {
    event.stopPropagation()
    if (agentState === 'idle') {
      void invoke('start_agent_command_from_hud')
    } else if (agentState === 'listening') {
      void invoke('stop_agent_command_from_hud')
    }
  }

  const handleSelectLanguage = (code: string) => {
    setDictationLanguage(code)
    window.localStorage.setItem(DICTATION_LANGUAGE_STORAGE_KEY, code)
    void invoke('set_dictation_language', { language: code })
    setPickerOpen(false)
  }

  return (
    // The window is now sized to fit the fully-expanded picker (see `HUD_MAX_HEIGHT` in
    // hud.rs) so it never needs a native resize - `pointer-events-none` here keeps the
    // large transparent remainder of that window from swallowing clicks meant for
    // whatever's on-screen behind it; only the actual visible content re-enables it below.
    <div className="pointer-events-none flex h-screen w-screen items-end justify-center bg-transparent">
      {state === 'idle' ? (
        // A small padded wrapper (not the whole window) carries the hover handlers, so
        // only the area right around the visible bar/button - and, once hovered, the
        // language picker stacked above it - is hoverable, not the full, much larger
        // transparent window behind it. The picker is a normal (non-absolute) flow
        // child stacked above the bar so the wrapper's own bounding box grows to
        // include it; that keeps hover continuous between the bar and the picker
        // and lets the bottom-anchored `items-end` on the outer container carry the
        // "grows upward" effect, purely via CSS.
        <div
          ref={hotRef}
          className="pointer-events-auto inline-flex flex-col items-center gap-1.5 p-1.5"
          onMouseEnter={() => setHovered(true)}
          onMouseLeave={() => {
            setHovered(false)
            setPickerOpen(false)
            handlePointerLeave()
          }}
        >
          {/* Always mounted (rather than conditionally rendered) so opening/closing animates via
              CSS transition instead of an abrupt mount/unmount "blink". Scrolls internally past
              `HUD_PICKER_MAX_VISIBLE_CHIPS` (6) chips - 6 * 36px chips + 5 * 6px gaps - instead of
              growing further, matching the window's fixed max height in hud.rs. */}
          <div
            className={`flex flex-col items-stretch gap-1.5 overflow-y-auto transition-all duration-200 ease-out ${
              pickerOpen ? 'max-h-[246px] opacity-100' : 'max-h-0 opacity-0'
            }`}
          >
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

          <div
            className={`flex items-center transition-all duration-200 ease-out ${
              hovered || meetingBadgeVisible ? 'gap-1.5' : 'gap-0'
            }`}
          >
            {/* Inner wrapper keeps the language/mic buttons' own spacing tied purely to
                `hovered`, so the meeting badge appearing/disappearing (which only affects the
                outer gap, below) never shifts their position. */}
            <div className={`flex items-center transition-all duration-200 ease-out ${hovered ? 'gap-1.5' : 'gap-0'}`}>
              {/* Always mounted, same class-toggling + transition-all pattern as the Mic button
                  below, so it grows/shrinks smoothly instead of popping in/out on hover. */}
              <button
                type="button"
                onClick={(event) => {
                  event.stopPropagation()
                  setPickerOpen((open) => !open)
                }}
                aria-label="Change dictation language"
                aria-expanded={pickerOpen}
                className={`flex items-center justify-center overflow-hidden rounded-full text-white shadow-lg transition-all duration-200 ease-out ${
                  hovered ? 'h-7 w-7 bg-black/80' : 'h-0 w-0 bg-black/0'
                }`}
              >
                <span
                  className={`flex items-center justify-center transition-opacity duration-150 ease-out ${
                    hovered ? 'opacity-100 delay-100' : 'opacity-0'
                  }`}
                >
                  {dictationLanguage === 'auto' ? (
                    <Globe className="h-4 w-4" />
                  ) : (
                    <span className="text-[11px] font-bold">{dictationLanguage}</span>
                  )}
                </span>
              </button>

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

              {/* Agent Command (Preview): only rendered once enabled in Settings > Beta.
                  Stays visible (not just on hover) once a command is in flight, same as
                  the meeting badge does, so the user can see it through to completion. */}
              {agentEnabled && (
                <button
                  type="button"
                  onClick={handleAgentToggle}
                  disabled={agentState === 'transcribing' || agentState === 'proposing'}
                  aria-label={
                    agentState === 'idle'
                      ? 'Start agent command'
                      : agentState === 'listening'
                        ? 'Stop and run agent command'
                        : 'Agent command in progress'
                  }
                  className={`flex items-center justify-center overflow-hidden rounded-full text-white shadow-lg transition-all duration-200 ease-out ${
                    hovered || agentState !== 'idle' ? 'h-7 w-7' : 'h-0 w-0'
                  } ${agentState === 'listening' ? 'bg-red-500' : 'bg-black/80'}`}
                >
                  <span
                    className={`flex items-center justify-center transition-opacity duration-150 ease-out ${
                      hovered || agentState !== 'idle' ? 'opacity-100 delay-100' : 'opacity-0'
                    }`}
                  >
                    {agentState === 'transcribing' || agentState === 'proposing' ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Bot className="h-4 w-4" />
                    )}
                  </span>
                </button>
              )}
            </div>

            {meetingBadge}
          </div>
        </div>
      ) : (
        <div
          ref={hotRef}
          onClick={isListening ? handleStop : undefined}
          onMouseEnter={() => setHovered(true)}
          onMouseLeave={() => {
            setHovered(false)
            handlePointerLeave()
          }}
          className={`pointer-events-auto flex items-center rounded-full bg-black/80 px-2 py-2 text-white shadow-lg transition-all duration-200 ease-out ${
            isListening ? 'cursor-pointer hover:bg-black/90' : ''
          } ${meetingBadgeVisible ? 'gap-1.5' : 'gap-0'}`}
        >
          <div className="flex items-center gap-1.5">
            {state === 'transcribing' ? (
              <>
                <span className="h-2.5 w-2.5 animate-pulse rounded-full bg-blue-400" />
                <span className="whitespace-nowrap text-sm font-medium">Transcribing…</span>
              </>
            ) : (
              <>
                <Mic className="h-4 w-4 shrink-0 text-gray-200" />
                <div className="flex h-5 items-end gap-1">
                  {levels.map((level, i) => (
                    <span
                      key={i}
                      className="w-1 rounded-full bg-gray-200 transition-[height] duration-75 ease-out"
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
                  className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-white/70 transition-colors hover:bg-white/20 hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </>
            )}
          </div>

          {meetingBadge}
        </div>
      )}
    </div>
  )
}
