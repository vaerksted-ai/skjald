'use client'

import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { Mic, X } from 'lucide-react'

type HudState = 'idle' | 'listening' | 'listening-handsfree' | 'transcribing'

interface DictationAudioLevel {
  rms: number
  peak: number
}

// Fixed per-bar weights give the live level meter an equalizer-like shape
// (taller in the middle) instead of a flat block, while every bar still
// reflects the *current* amplitude rather than a scrolling history.
const BAR_WEIGHTS = [0.4, 0.6, 0.8, 1, 1, 0.8, 0.6, 0.4]

function emptyLevels(): number[] {
  return Array(BAR_WEIGHTS.length).fill(0)
}

export default function DictationHudPage() {
  const [state, setState] = useState<HudState>('idle')
  const [levels, setLevels] = useState<number[]>(emptyLevels)
  const [hovered, setHovered] = useState(false)

  const isListening = state === 'listening' || state === 'listening-handsfree'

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
      setLevels(BAR_WEIGHTS.map((weight) => amplitude * weight))
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [isListening])

  const handleStart = () => {
    if (state !== 'idle') return
    void invoke('start_dictation_from_hud')
  }

  const handleStop = (event: React.MouseEvent) => {
    event.stopPropagation()
    void invoke('stop_dictation_from_hud')
  }

  return (
    <div className="flex h-screen w-screen items-end justify-center bg-transparent">
      {state === 'idle' ? (
        // A small padded wrapper (not the whole window) carries the hover handlers, so
        // only the area right around the visible bar/button is hoverable - not the full,
        // much larger transparent window behind it.
        <div
          className="inline-flex items-center justify-center p-1.5"
          onMouseEnter={() => setHovered(true)}
          onMouseLeave={() => setHovered(false)}
        >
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
      )}
    </div>
  )
}
