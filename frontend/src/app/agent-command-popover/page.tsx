'use client'

import { useEffect, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { Loader2, X } from 'lucide-react'

type ExecState = 'reviewing' | 'running' | 'done' | 'error'

function progressLabel(data: unknown): string {
  if (data && typeof data === 'object') {
    const record = data as Record<string, unknown>
    for (const key of ['message', 'step', 'action']) {
      if (typeof record[key] === 'string') return record[key] as string
    }
  }
  return JSON.stringify(data)
}

export default function AgentCommandPopoverPage() {
  const [plan, setPlan] = useState('')
  const [execState, setExecState] = useState<ExecState>('reviewing')
  const [progressLines, setProgressLines] = useState<string[]>([])
  const [errorMessage, setErrorMessage] = useState('')
  const textareaRef = useRef<HTMLTextAreaElement | null>(null)

  // Each new proposal resets the panel back to a fresh review state, in case a
  // prior run's progress/error is still on screen from before the window was hidden.
  useEffect(() => {
    const unlisten = listen<string>('agent-command-proposal', (event) => {
      setPlan(event.payload)
      setExecState('reviewing')
      setProgressLines([])
      setErrorMessage('')
      requestAnimationFrame(() => textareaRef.current?.focus())
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<unknown>('agent-command-progress', (event) => {
      setProgressLines((lines) => [...lines, progressLabel(event.payload)])
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const unlisten = listen('agent-command-done', () => {
      setExecState('done')
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const unlisten = listen<string>('agent-command-error', (event) => {
      setExecState('error')
      setErrorMessage(event.payload)
    })

    return () => {
      unlisten.then((fn) => fn())
    }
  }, [])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && execState === 'reviewing') {
        void invoke('cancel_agent_action_plan')
      }
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [execState])

  const handleAccept = () => {
    setExecState('running')
    setProgressLines([])
    void invoke('submit_agent_action_plan', { plan })
  }

  const handleDismiss = () => {
    void invoke('cancel_agent_action_plan')
  }

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden rounded-lg border border-gray-200 bg-white text-gray-900">
      <div className="flex items-center justify-between border-b border-gray-200 px-3 py-2">
        <span className="text-sm font-semibold">Agent Command (Preview)</span>
        <button
          type="button"
          onClick={handleDismiss}
          aria-label="Close"
          className="flex h-6 w-6 items-center justify-center rounded-full text-gray-400 transition-colors hover:bg-gray-100 hover:text-gray-700"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="flex flex-1 flex-col gap-2 overflow-hidden p-3">
        {execState === 'reviewing' ? (
          <>
            <p className="text-xs text-gray-500">
              Review and edit the proposed steps, then run them on your desktop.
            </p>
            <textarea
              ref={textareaRef}
              value={plan}
              onChange={(event) => setPlan(event.target.value)}
              spellCheck={false}
              className="flex-1 resize-none rounded-md border border-gray-200 p-2 text-sm text-gray-900 outline-none focus:border-blue-400"
            />
          </>
        ) : (
          <div className="flex-1 overflow-y-auto rounded-md border border-gray-200 bg-gray-50 p-2 text-xs text-gray-700">
            {execState === 'running' && progressLines.length === 0 && (
              <div className="flex items-center gap-2 text-gray-500">
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                Starting…
              </div>
            )}
            {progressLines.map((line, index) => (
              <div key={index} className="py-0.5">
                {line}
              </div>
            ))}
            {execState === 'error' && <div className="mt-2 text-red-600">{errorMessage}</div>}
            {execState === 'done' && <div className="mt-2 font-medium text-green-600">Done.</div>}
          </div>
        )}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-gray-200 px-3 py-2">
        {execState === 'reviewing' && (
          <>
            <button
              type="button"
              onClick={handleDismiss}
              className="rounded-md px-3 py-1.5 text-sm text-gray-600 transition-colors hover:bg-gray-100"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={handleAccept}
              disabled={!plan.trim()}
              className="rounded-md bg-blue-600 px-3 py-1.5 text-sm font-medium text-white transition-colors hover:bg-blue-700 disabled:cursor-not-allowed disabled:opacity-50"
            >
              Accept
            </button>
          </>
        )}
        {(execState === 'done' || execState === 'error') && (
          <button
            type="button"
            onClick={handleDismiss}
            className="rounded-md px-3 py-1.5 text-sm text-gray-600 transition-colors hover:bg-gray-100"
          >
            Close
          </button>
        )}
        {execState === 'running' && <span className="text-xs text-gray-400">Running…</span>}
      </div>
    </div>
  )
}
