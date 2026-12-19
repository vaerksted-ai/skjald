'use client'

import './globals.css'
import './fonts.css'
import { usePathname } from 'next/navigation'
import { SidebarProvider } from '@/components/Sidebar/SidebarProvider'
import { IosShell } from '@/components/ios/IosShell'
import { DeskShell } from '@/components/desk/DeskShell'
import { useIsIOSPhone } from '@/hooks/usePlatform'
import AnalyticsProvider from '@/components/AnalyticsProvider'
import { Toaster, toast } from 'sonner'
import "sonner/dist/styles.css"
import { useState, useEffect, useCallback, useRef } from 'react'
import { listen, UnlistenFn } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { ThemeProvider } from '@/components/ThemeProvider'
import { THEME_BOOT_SCRIPT } from '@/lib/theme'
import { DYNAMIC_TYPE_BOOT_SCRIPT } from '@/lib/dynamicType'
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
import { ImportAudioDialog, ImportDropOverlay, OpenedFileHandler } from '@/components/ImportAudio'
import { WatchConsentCard } from '@/components/recording/WatchConsentCard'
import { ImportDialogProvider } from '@/contexts/ImportDialogContext'
import { ImportJobProvider } from '@/contexts/ImportJobContext'
import { isImportableExtension, getAudioFormatsDisplayList } from '@/constants/audioFormats'

// The dictation HUD is a separate, tiny always-on-top overlay window (see
// frontend/src-tauri/src/dictation/hud.rs) - it must never mount the full app shell
// (sidebar, onboarding flow, tray/drag-drop listeners, etc.), so it's routed around
// MainAppShell entirely rather than just visually hidden.
const DICTATION_HUD_PATH = '/dictation-hud'

// export { metadata } from './metadata'

function MainAppShell({ children }: { children: React.ReactNode }) {
  // iPhone swaps the sidebar for a top nav bar; desktop and iPad keep the sidebar.
  const isIOSPhone = useIsIOSPhone()
  const [showOnboarding, setShowOnboarding] = useState(false)
  const [onboardingCompleted, setOnboardingCompleted] = useState(false)
  // False until the core has said whether onboarding is done. Until then nothing but the empty window
  // renders: showing the main shell for that first moment mounted the sidebar, whose permission hook
  // lists the audio devices and made macOS ask for the microphone behind the first welcome page.
  const [onboardingChecked, setOnboardingChecked] = useState(false)

  // Import audio state
  const [showDropOverlay, setShowDropOverlay] = useState(false)
  const [showImportDialog, setShowImportDialog] = useState(false)
  const [importFilePath, setImportFilePath] = useState<string | null>(null)
  // Set when Start was pressed on the file the sheet holds (the import then owns the file).
  const importStartedRef = useRef(false)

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
        setOnboardingChecked(true)
      })
      .catch((error) => {
        console.error('[Layout] Failed to check onboarding status:', error)
        // Default to showing onboarding if we can't check
        setShowOnboarding(true)
        setOnboardingCompleted(false)
        setOnboardingChecked(true)
      })
  }, [])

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
      return !!ext && isImportableExtension(ext);
    });

    if (audioFile) {
      console.log('[Layout] Audio file dropped:', audioFile);
      setImportFilePath(audioFile);
      setShowImportDialog(true);
    } else if (paths.length > 0) {
      toast.error('Please drop an audio file or a transcript', {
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
      // A file another app sent sits in the core's import inbox; if it was not imported, drop it.
      if (importFilePath && !importStartedRef.current) {
        invoke('import_discard_inbox_file', { path: importFilePath }).catch(() => {})
      }
      importStartedRef.current = false
      setImportFilePath(null);
    }
  }, [importFilePath]);

  // Handler for ImportDialogProvider - opens import dialog from any child component
  // A file sent while the sheet is already open replaces the one shown there; a replaced file
  // another app sent is dropped from the inbox (the core ignores any other path).
  const handleOpenImportDialog = useCallback((filePath?: string | null) => {
    setImportFilePath((previous) => {
      const next = filePath ?? null;
      if (previous && previous !== next) invoke('import_discard_inbox_file', { path: previous }).catch(() => {});
      return next;
    });
    setShowImportDialog(true);
  }, []);

  const handleOnboardingComplete = () => {
    console.log('[Layout] Onboarding completed, reloading app')
    setShowOnboarding(false)
    setOnboardingCompleted(true)
    // Notification setup (and its OS prompt) waits for this point; see lib.rs `setup`.
    invoke('start_notification_system')
      .catch((e) => console.warn('[Layout] start_notification_system failed:', e))
      .finally(() => window.location.reload())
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
                          <ImportJobProvider>
                            {/* Download progress toasts for background downloads. On iPhone the
                                Home timeline shows the speech model download as a card instead. */}
                            {!isIOSPhone && <DownloadProgressToastProvider />}

                            {/* Show onboarding or main app */}
                            {!onboardingChecked ? null : showOnboarding ? (
                              <OnboardingFlow onComplete={handleOnboardingComplete} />
                            ) : isIOSPhone ? (
                              <IosShell>{children}</IosShell>
                            ) : (
                              <DeskShell>{children}</DeskShell>
                            )}
                            {/* Import audio overlay and dialog */}
                            <ImportDropOverlay visible={showDropOverlay} onClose={() => setShowDropOverlay(false)} />
                            <ImportAudioDialog
                              open={showImportDialog}
                              onOpenChange={handleImportDialogClose}
                              preselectedFile={importFilePath}
                              onComplete={() => { importStartedRef.current = true }}
                            />
                            {/* A file sent from another app (Open in, Share, Open With) */}
                            {!showOnboarding && onboardingCompleted && <OpenedFileHandler />}
                            <WatchConsentCard />
                          </ImportJobProvider>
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

      {/* The Send toast is a top pill: 120 px down on the phone (design handoff v5). */}
      {/* Glass card in the app's own tokens instead of sonner's flat rich colours; only the
          icon and a hairline carry the kind. No close button: toasts dismiss themselves and
          on a phone its floating circle sat outside the card. */}
      {/* `expand` keeps simultaneous toasts (the transcriber and the language model downloading
          together) laid out one under the other; sonner's default folds them into an overlapping stack. */}
      <Toaster
        expand
        gap={10}
        visibleToasts={5}
        position="bottom-center"
        offset={{ top: isIOSPhone ? 120 : 32 }}
        toastOptions={{
          unstyled: true,
          classNames: {
            toast:
              'glass-sheet pointer-events-auto flex w-full items-start gap-3 !rounded-2xl border-[0.5px] border-border px-4 py-3.5 text-fg shadow-lg',
            title: 'text-[0.9375rem] font-semibold leading-snug text-fg',
            description: 'mt-0.5 text-[0.8438rem] leading-snug text-muted',
            icon: 'mt-0.5 shrink-0',
            error: '!border-pink/60 [&_[data-icon]]:text-pink',
            success: '[&_[data-icon]]:text-cyan',
            actionButton: 'rounded-full bg-sunset-deep px-3 py-1.5 text-[0.8125rem] font-medium text-on-sunset',
            cancelButton: 'rounded-full border-[0.5px] border-border px-3 py-1.5 text-[0.8125rem] text-fg',
          },
        }}
      />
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
    // `dark` is the default look; the boot script swaps it to `light` before first paint.
    <html lang="en" className="dark" suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: THEME_BOOT_SCRIPT }} />
        <script dangerouslySetInnerHTML={{ __html: DYNAMIC_TYPE_BOOT_SCRIPT }} />
      </head>
      <body
        className={`font-sans antialiased${
          isDictationHud ? ' bg-transparent' : ''
        }`}
      >
        <ThemeProvider>
          {isDictationHud ? children : <MainAppShell>{children}</MainAppShell>}
        </ThemeProvider>
      </body>
    </html>
  )
}
