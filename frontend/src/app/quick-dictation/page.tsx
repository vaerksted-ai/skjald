'use client'

import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { writeText } from '@tauri-apps/plugin-clipboard-manager'
import { Button } from '@/components/ui/button'
import { toast } from 'sonner'

// iOS dictation Phase 2, Step 2: opened via the skjalddictation://quick-dictation deep link from
// the Skjald keyboard extension's mic button (a custom keyboard can't record audio itself - see
// KeyboardViewController.swift's comment). Starts recording on mount using the same
// DictationSession pipeline as everywhere else in the app, and on stop copies the transcript to
// the clipboard for the keyboard to pick up once the user taps the "Back to [App]" banner iOS
// shows automatically. Deliberately minimal - this is a brief utility screen, not a full page.
type Status = 'starting' | 'listening' | 'stopping' | 'done' | 'error'

export default function QuickDictationPage() {
  const [status, setStatus] = useState<Status>('starting')
  const [message, setMessage] = useState<string | null>(null)
  const startedRef = useRef(false)

  useEffect(() => {
    // Effects can run twice in dev/StrictMode - a second start would collide with the dictation
    // session guard Rust already enforces, so only ever fire this once per mount.
    if (startedRef.current) return
    startedRef.current = true

    invoke('ios_quick_dictation_start')
      .then(() => setStatus('listening'))
      .catch((error) => {
        console.error('[QuickDictation] Failed to start:', error)
        setStatus('error')
        setMessage(String(error))
      })
  }, [])

  const handleStop = async () => {
    setStatus('stopping')
    try {
      const text = await invoke<string>('ios_quick_dictation_stop')
      if (!text) {
        setStatus('done')
        setMessage('No speech detected.')
        return
      }
      await writeText(text)
      setStatus('done')
      setMessage(`Copied ${text.length} characters. Go back and tap "Insert dictated text" on the keyboard.`)
    } catch (error) {
      console.error('[QuickDictation] Failed to stop:', error)
      setStatus('error')
      setMessage(String(error))
      toast.error('Dictation failed', { description: String(error) })
    }
  }

  return (
    <div className="flex h-screen flex-col items-center justify-center gap-6 p-8 text-center">
      {status === 'starting' && <p className="text-lg">Starting…</p>}

      {status === 'listening' && (
        <>
          <p className="text-lg font-medium">Listening…</p>
          <Button size="lg" variant="destructive" onClick={handleStop}>
            Stop
          </Button>
        </>
      )}

      {status === 'stopping' && <p className="text-lg">Transcribing…</p>}

      {(status === 'done' || status === 'error') && (
        <>
          <p className="text-lg">{message}</p>
          <p className="text-sm text-muted-foreground">You can close this and switch back to what you were typing in.</p>
        </>
      )}
    </div>
  )
}
