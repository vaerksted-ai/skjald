'use client'

import './globals.css'
import { Schibsted_Grotesk, JetBrains_Mono, Newsreader } from 'next/font/google'
import { usePathname, useRouter } from 'next/navigation'
import Sidebar from '@/components/Sidebar'
import { SidebarProvider } from '@/components/Sidebar/SidebarProvider'
import MainContent from '@/components/MainContent'
import { IosShell } from '@/components/ios/IosShell'
import { useIsIOSPhone } from '@/hooks/usePlatform'
import AnalyticsProvider from '@/components/AnalyticsProvider'
import { Toaster, toast } from 'sonner'
import "sonner/dist/styles.css"
import { useState, useEffect, useCallback } from 'react'
import { listen, UnlistenFn } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { TooltipProvider } from '@/components/ui/tooltip'
import { RecordingStateProvider } from '@/contexts/RecordingStateContext'
import { OllamaDownloadProvider } from '@/contexts/OllamaDownloadContext'
import { TranscriptProvider } from '@/contexts/TranscriptContext'
import { ConfigProvider } from '@/contexts/ConfigContext'
import { OnboardingProvider } from '@/contexts/OnboardingContext'
import { OnboardingFlow } from '@/components/onboarding'
import { DownloadProgressToastProvider } from '@/components/shared/DownloadProgressToast'
import { UpdateCheckProvider } from '@/components/UpdateCheckProvider'
import { RecordingPostProcessingProvider } from '@/contexts/RecordingPostProcessingProvider'
import { ImportAudioDialog, ImportDropOverlay } from '@/components/ImportAudio'
import { ImportDialogProvider } from '@/contexts/ImportDialogContext'
import { isAudioExtension, getAudioFormatsDisplayList } from '@/constants/audioFormats'
import { onOpenUrl, getCurrent as getCurrentDeepLinkUrls } from '@tauri-apps/plugin-deep-link'

// iOS dictation Phase 2, Step 2: the Skjald keyboard extension's mic button can't record audio
// itself (no custom keyboard can - a hard Apple sandbox restriction), so it opens the app via
// this URL instead; the app records/transcribes and hands the result back via the clipboard for
// the keyboard to pick up on return. See frontend/src-tauri/gen/apple/SkjaldDictationKeyboard/
// KeyboardViewController.swift and the /quick-dictation route.
const QUICK_DICTATION_URL_PATH = 'quick-dictation'

// The dictation HUD is a separate, tiny always-on-top overlay window (see
// frontend/src-tauri/src/dictation/hud.rs) - it must never mount the full app shell
// (sidebar, onboarding flow, tray/drag-drop listeners, etc.), so it's routed around
// MainAppShell entirely rather than just visually hidden.
const DICTATION_HUD_PATH = '/dictation-hud'

const schibstedGrotesk = Schibsted_Grotesk({
  subsets: ['latin'],
  weight: ['400', '500', '600', '700'],
  variable: '--font-schibsted-grotesk',
})

const jetbrainsMono = JetBrains_Mono({
  subsets: ['latin'],
  weight: ['400', '500'],
  variable: '--font-jetbrains-mono',
})

const newsreader = Newsreader({
  subsets: ['latin'],
  weight: ['400', '500'],
  style: ['normal', 'italic'],
  variable: '--font-newsreader',
})

// export { metadata } from './metadata'

function MainAppShell({ children }: { children: React.ReactNode }) {
  // iPhone swaps the sidebar for a top nav bar; desktop and iPad keep the sidebar.
  const isIOSPhone = useIsIOSPhone()
  const router = useRouter()
  const [showOnboarding, setShowOnboarding] = useState(false)
  const [onboardingCompleted, setOnboardingCompleted] = useState(false)

  // Import audio state
  const [showDropOverlay, setShowDropOverlay] = useState(false)
  const [showImportDialog, setShowImportDialog] = useState(false)
  const [importFilePath, setImportFilePath] = useState<string | null>(null)

  useEffect(() => {
    // Check onboarding status first
    invoke<{ completed: boolean } | null>('get_onboarding_status')
      .then((status) => {
        const isComplete = status?.completed ?? false
        setOnboardingCompleted(isComplete)

        if (!isComplete) {
          console.log('[Layout] Onboarding not completed, showing onboarding flow')
          setShowOnboarding(true)
        } else {
          console.log('[Layout] Onboarding completed, showing main app')
        }
      })
      .catch((error) => {
        console.error('[Layout] Failed to check onboarding status:', error)
        // Default to showing onboarding if we can't check
        setShowOnboarding(true)
        setOnboardingCompleted(false)
      })
  }, [])

  // Handle the skjalddictation://quick-dictation deep link from the keyboard extension, both
  // cold-start (app launched by the URL) and while-running (app was already open) - see
  // QUICK_DICTATION_URL_PATH's comment above.
  useEffect(() => {
    const navigateIfQuickDictation = (urls: string[]) => {
      if (urls.some((u) => u.includes(QUICK_DICTATION_URL_PATH))) {
        router.push('/quick-dictation')
      }
    }

    getCurrentDeepLinkUrls()
      .then((urls) => {
        if (urls) navigateIfQuickDictation(urls)
      })
      .catch((error) => {
        console.error('[Layout] Failed to read current deep link URLs:', error)
      })

    const unlistenPromise = onOpenUrl(navigateIfQuickDictation)
    return () => {
      unlistenPromise.then((unlisten) => unlisten()).catch(() => {})
    }
  }, [router])

  // Disable context menu in production
  useEffect(() => {
    if (process.env.NODE_ENV === 'production') {
      const handleContextMenu = (e: MouseEvent) => e.preventDefault();
      document.addEventListener('contextmenu', handleContextMenu);
      return () => document.removeEventListener('contextmenu', handleContextMenu);
    }
  }, []);
  useEffect(() => {
    // Listen for tray recording toggle request
    const unlisten = listen('request-recording-toggle', () => {
      console.log('[Layout] Received request-recording-toggle from tray');

      if (showOnboarding) {
        toast.error("Please complete setup first", {
          description: "You need to finish onboarding before you can start recording."
        });
      } else {
        // If in main app, forward to useRecordingStart via window event
        console.log('[Layout] Forwarding to start-recording-from-sidebar');
        window.dispatchEvent(new CustomEvent('start-recording-from-sidebar'));
      }
    });

    return () => {
      unlisten.then(fn => fn());
    };
  }, [showOnboarding]);

  // Handle file drop for audio import
  const handleFileDrop = useCallback((paths: string[]) => {
    // Find the first audio file
    const audioFile = paths.find(p => {
      const ext = p.split('.').pop()?.toLowerCase();
      return !!ext && isAudioExtension(ext);
    });

    if (audioFile) {
      console.log('[Layout] Audio file dropped:', audioFile);
      setImportFilePath(audioFile);
      setShowImportDialog(true);
    } else if (paths.length > 0) {
      toast.error('Please drop an audio file', {
        description: `Supported formats: ${getAudioFormatsDisplayList()}`
      });
    }
  }, []);

  // Listen for drag-drop events
  useEffect(() => {
    if (showOnboarding) return; // Don't handle drops during onboarding

    const unlisteners: UnlistenFn[] = [];
    const cleanedUpRef = { current: false };

    const setupListeners = async () => {
      // Drag enter/over - show overlay
      const unlistenDragEnter = await listen('tauri://drag-enter', () => {
        setShowDropOverlay(true);
      });
      if (cleanedUpRef.current) {
        unlistenDragEnter();
        return;
      }
      unlisteners.push(unlistenDragEnter);

      // Drag leave - hide overlay
      const unlistenDragLeave = await listen('tauri://drag-leave', () => {
        setShowDropOverlay(false);
      });
      if (cleanedUpRef.current) {
        unlistenDragLeave();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenDragLeave);

      // Drop - process files
      const unlistenDrop = await listen<{ paths: string[] }>('tauri://drag-drop', (event) => {
        setShowDropOverlay(false);
        handleFileDrop(event.payload.paths);
      });
      if (cleanedUpRef.current) {
        unlistenDrop();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenDrop);
    };

    setupListeners();

    return () => {
      cleanedUpRef.current = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [showOnboarding, handleFileDrop]);

  // Handle import dialog close
  const handleImportDialogClose = useCallback((open: boolean) => {
    setShowImportDialog(open);
    if (!open) {
      setImportFilePath(null);
    }
  }, []);

  // Handler for ImportDialogProvider - opens import dialog from any child component
  const handleOpenImportDialog = useCallback((filePath?: string | null) => {
    setImportFilePath(filePath ?? null);
    setShowImportDialog(true);
  }, []);

  const handleOnboardingComplete = () => {
    console.log('[Layout] Onboarding completed, reloading app')
    setShowOnboarding(false)
    setOnboardingCompleted(true)
    // Optionally reload the window to ensure all state is fresh
    window.location.reload()
  }

  return (
    <>
      <AnalyticsProvider>
        <RecordingStateProvider>
          <TranscriptProvider>
            <ConfigProvider>
              <OllamaDownloadProvider>
                <OnboardingProvider>
                  <UpdateCheckProvider>
                    <SidebarProvider>
                      <TooltipProvider>
                        <RecordingPostProcessingProvider>
                          <ImportDialogProvider onOpen={handleOpenImportDialog}>
                            {/* Download progress toast provider - listens for background downloads */}
                            <DownloadProgressToastProvider />

                            {/* Show onboarding or main app */}
                            {showOnboarding ? (
                              <OnboardingFlow onComplete={handleOnboardingComplete} />
                            ) : isIOSPhone ? (
                              <IosShell>{children}</IosShell>
                            ) : (
                              <div className="flex">
                                <Sidebar />
                                <MainContent>{children}</MainContent>
                              </div>
                            )}
                            {/* Import audio overlay and dialog */}
                            <ImportDropOverlay visible={showDropOverlay} />
                            <ImportAudioDialog
                              open={showImportDialog}
                              onOpenChange={handleImportDialogClose}
                              preselectedFile={importFilePath}
                            />
                          </ImportDialogProvider>
                        </RecordingPostProcessingProvider>
                      </TooltipProvider>
                    </SidebarProvider>
                  </UpdateCheckProvider>
                </OnboardingProvider>
              </OllamaDownloadProvider>
            </ConfigProvider>
          </TranscriptProvider>
        </RecordingStateProvider>
      </AnalyticsProvider>

      <Toaster position="bottom-center" richColors closeButton />
    </>
  )
}

export default function RootLayout({
  children,
}: {
  children: React.ReactNode
}) {
  const pathname = usePathname()
  const isDictationHud = pathname === DICTATION_HUD_PATH

  return (
    <html lang="en">
      <body
        className={`${schibstedGrotesk.variable} ${jetbrainsMono.variable} ${newsreader.variable} font-sans antialiased${
          isDictationHud ? ' bg-transparent' : ''
        }`}
      >
        {isDictationHud ? children : <MainAppShell>{children}</MainAppShell>}
      </body>
    </html>
  )
}
