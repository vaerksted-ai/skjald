'use client'

import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'

type HudState = 'idle' | 'listening' | 'listening-handsfree' | 'transcribing'

export default function DictationHudPage() {
  const [state, setState] = useState<HudState>('idle')

  useEffect(() => {
    const unlisten = listen<HudState>('dictation-hud-state', (event) => {
      setState(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  return (
    <div className="flex h-screen w-screen items-center justify-center bg-transparent">
      <div className="flex items-center gap-2 rounded-full bg-black/80 px-4 py-2 text-white shadow-lg">
        {state === 'idle' ? (
          <>
            <span className="h-2.5 w-2.5 rounded-full bg-gray-400" />
            <span className="text-sm font-medium">Ready to dictate</span>
          </>
        ) : state === 'listening' ? (
          <>
            <span className="relative flex h-2.5 w-2.5">
              <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-red-500 opacity-75" />
              <span className="relative inline-flex h-2.5 w-2.5 rounded-full bg-red-500" />
            </span>
            <span className="text-sm font-medium">Listening…</span>
          </>
        ) : state === 'listening-handsfree' ? (
          <>
            <span className="relative flex h-2.5 w-2.5">
              <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-red-500 opacity-75" />
              <span className="relative inline-flex h-2.5 w-2.5 rounded-full bg-red-500" />
            </span>
            <span className="text-sm font-medium">Hands-free — press shortcut again to stop</span>
          </>
        ) : (
          <>
            <span className="h-2.5 w-2.5 animate-pulse rounded-full bg-blue-400" />
            <span className="text-sm font-medium">Transcribing…</span>
          </>
        )}
      </div>
    </div>
  )
}
