'use client';

import React, { createContext, useContext, useState, useEffect, useRef, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { PermissionStatus, OnboardingPermissions } from '@/types/onboarding';
import { resolveOnboardingSummaryModelStatus } from '@/lib/onboarding-summary-model';
import { DEFAULT_PARAKEET_MODEL as PARAKEET_MODEL, DEFAULT_WHISPER_MODEL as WHISPER_MODEL } from '@/constants/modelDefaults';
import type { ParakeetDownloadProgressEvent } from '@/lib/parakeet';

type TranscriptProvider = 'parakeet' | 'localWhisper';

interface OnboardingStatus {
  version: string;
  completed: boolean;
  current_step: number;
  model_status: {
    parakeet: string;
    summary: string;
    selected_summary_model?: string;
    selected_transcript_provider?: string;
    selected_transcript_model?: string;
  };
  last_updated: string;
}

interface SummaryModelProgressInfo {
  percent: number;
  downloadedMb: number;
  totalMb: number;
  speedMbps: number;
}

interface TranscriptEngineProgressInfo {
  percent: number;
  downloadedMb: number;
  totalMb: number;
  speedMbps: number;
}

interface OnboardingContextType {
  currentStep: number;
  transcriptEngineDownloaded: boolean;
  transcriptEngineProgress: number;
  transcriptEngineProgressInfo: TranscriptEngineProgressInfo;
  recommendedTranscriptProvider: TranscriptProvider | '';
  recommendedTranscriptModel: string;
  selectedTranscriptProvider: TranscriptProvider | '';
  selectedTranscriptModel: string;
  summaryModelDownloaded: boolean;
  summaryModelProgress: number;
  summaryModelProgressInfo: SummaryModelProgressInfo;
  selectedSummaryModel: string;
  recommendedSummaryModel: string;
  summaryModelSkipped: boolean;
  databaseExists: boolean;
  isBackgroundDownloading: boolean;
  // Permissions
  permissions: OnboardingPermissions;
  permissionsSkipped: boolean;
  // Navigation
  goToStep: (step: number) => void;
  goNext: () => void;
  goPrevious: () => void;
  // Setters
  setTranscriptEngineDownloaded: (value: boolean) => void;
  setSelectedTranscriptProvider: (provider: TranscriptProvider, model?: string) => void;
  setSummaryModelDownloaded: (value: boolean) => void;
  setSelectedSummaryModel: (value: string) => void;
  setSummaryModelSkipped: (value: boolean) => void;
  setDatabaseExists: (value: boolean) => void;
  setPermissionStatus: (permission: keyof OnboardingPermissions, status: PermissionStatus) => void;
  setPermissionsSkipped: (value: boolean) => void;
  completeOnboarding: () => Promise<void>;
  initializeDatabase: () => Promise<void>;
  startBackgroundDownloads: (options: StartBackgroundDownloadsOptions) => Promise<void>;
  retryTranscriptEngineDownload: () => Promise<void>;
}

interface StartBackgroundDownloadsOptions {
  includeTranscriptEngine: boolean;
  transcriptProvider?: TranscriptProvider;
  transcriptModel?: string;
  includeSummary: boolean;
  summaryModel?: string;
}

const OnboardingContext = createContext<OnboardingContextType | undefined>(undefined);

export function OnboardingProvider({ children }: { children: React.ReactNode }) {
  const [currentStep, setCurrentStep] = useState(1);
  const [completed, setCompleted] = useState(false);

  const [transcriptEngineDownloaded, setTranscriptEngineDownloaded] = useState(false);
  const [transcriptEngineProgress, setTranscriptEngineProgress] = useState(0);
  const [transcriptEngineProgressInfo, setTranscriptEngineProgressInfo] = useState<TranscriptEngineProgressInfo>({
    percent: 0,
    downloadedMb: 0,
    totalMb: 0,
    speedMbps: 0,
  });
  const [recommendedTranscriptProvider, setRecommendedTranscriptProvider] = useState<TranscriptProvider | ''>('');
  const [recommendedTranscriptModel, setRecommendedTranscriptModel] = useState<string>('');
  const [selectedTranscriptProvider, setSelectedTranscriptProviderState] = useState<TranscriptProvider | ''>('');
  const [selectedTranscriptModel, setSelectedTranscriptModel] = useState<string>('');

  const [summaryModelDownloaded, setSummaryModelDownloaded] = useState(false);
  const [summaryModelProgress, setSummaryModelProgress] = useState(0);
  const [summaryModelProgressInfo, setSummaryModelProgressInfo] = useState<SummaryModelProgressInfo>({
    percent: 0,
    downloadedMb: 0,
    totalMb: 0,
    speedMbps: 0,
  });
  const [selectedSummaryModel, setSelectedSummaryModel] = useState<string>('');
  const [recommendedSummaryModel, setRecommendedSummaryModel] = useState<string>('');
  const [summaryModelSkipped, setSummaryModelSkipped] = useState(false);
  const [databaseExists, setDatabaseExists] = useState(false);
  const [isBackgroundDownloading, setIsBackgroundDownloading] = useState(false);

  // Permissions state
  const [permissions, setPermissions] = useState<OnboardingPermissions>({
    microphone: 'not_determined',
    systemAudio: 'not_determined',
    screenRecording: 'not_determined',
  });
  const [permissionsSkipped, setPermissionsSkipped] = useState(false);

  const saveTimeoutRef = useRef<NodeJS.Timeout>();

  // Picks a default model for a given provider (only one variant of each is offered during
  // onboarding - Parakeet's default, or Whisper large-v3-turbo).
  const defaultModelForProvider = (provider: TranscriptProvider) =>
    provider === 'parakeet' ? PARAKEET_MODEL : WHISPER_MODEL;

  const setSelectedTranscriptProvider = useCallback((provider: TranscriptProvider, model?: string) => {
    setSelectedTranscriptProviderState(provider);
    setSelectedTranscriptModel(model || defaultModelForProvider(provider));
  }, []);

  const checkTranscriptEngineDownloaded = async (provider: TranscriptProvider, model: string) => {
    try {
      if (provider === 'parakeet') {
        await invoke('parakeet_init');
        return await invoke<boolean>('parakeet_has_available_models');
      }

      await invoke('whisper_init');
      const models = await invoke<any[]>('whisper_get_available_models');
      const match = models.find((m) => m.name === model);
      return match?.status === 'Available';
    } catch (error) {
      console.warn('[OnboardingContext] Failed to check transcript engine status:', error);
      return false;
    }
  };

  const initializeTranscriptEngineSelection = async (
    preferredProvider: TranscriptProvider | '' = selectedTranscriptProvider,
    preferredModel = selectedTranscriptModel
  ) => {
    try {
      const recommendation = await invoke<{ provider: string; model: string }>(
        'api_get_recommended_transcript_engine'
      );
      const recProvider: TranscriptProvider = recommendation.provider === 'localWhisper' ? 'localWhisper' : 'parakeet';
      setRecommendedTranscriptProvider(recProvider);
      setRecommendedTranscriptModel(recommendation.model);

      const providerToUse = preferredProvider || recProvider;
      const modelToUse = preferredModel || (providerToUse === recProvider ? recommendation.model : defaultModelForProvider(providerToUse));
      setSelectedTranscriptProviderState(providerToUse);
      setSelectedTranscriptModel(modelToUse);

      const downloaded = await checkTranscriptEngineDownloaded(providerToUse, modelToUse);
      setTranscriptEngineDownloaded(downloaded);

      console.log('[OnboardingContext] Set recommended transcript engine:', recProvider, '-> selected:', providerToUse);
      return { provider: providerToUse, model: modelToUse, downloaded };
    } catch (error) {
      console.error('[OnboardingContext] Failed to initialize transcript engine selection:', error);
      return null;
    }
  };

  const initializeSummaryModelSelection = async (preferredModel = selectedSummaryModel) => {
    try {
      const recommendedModel = await invoke<string>('builtin_ai_get_recommended_model');
      setRecommendedSummaryModel(recommendedModel);
      const modelToCheck = preferredModel || recommendedModel;
      setSelectedSummaryModel(modelToCheck);

      const selectedModelReady = await invoke<boolean>('builtin_ai_is_model_ready', {
        modelName: modelToCheck,
        refresh: true,
      });
      const resolved = resolveOnboardingSummaryModelStatus({
        selectedModel: preferredModel,
        recommendedModel,
        selectedModelReady,
      });

      setSelectedSummaryModel(resolved.selectedSummaryModel);
      setSummaryModelDownloaded(resolved.summaryModelDownloaded);
      console.log('[OnboardingContext] Set recommended model:', resolved.selectedSummaryModel);

      return resolved;
    } catch (error) {
      console.error('[OnboardingContext] Failed initialize summary model:', error);
      return null;
    }
  };

  const requestSummaryModelDownload = (modelName: string) => {
    console.log('[OnboardingContext] Starting Summary Model download');
    invoke('builtin_ai_download_model', { modelName })
      .catch(err => {
        if (String(err).includes('Download already in progress')) {
          return;
        }
        console.error('[OnboardingContext] Failed to start Summary Model download:', err);
      });
  };

  const initializeDatabase = async () => {
    console.log('[OnboardingContext] Initializing database');

    try {
      // Only seed a fresh database on first launch. This effect reruns on every mount of
      // OnboardingProvider - including the window.location.reload() that onboarding itself
      // triggers after completeOnboarding() has just saved the user's chosen transcript
      // engine - so without this guard, initialize_fresh_database would immediately
      // overwrite that choice with the platform's recommended default.
      const isFirstLaunch = await invoke<boolean>('check_first_launch');
      if (!isFirstLaunch) {
        console.log('[OnboardingContext] Database already initialized, skipping fresh init');
        setDatabaseExists(true);
        return;
      }

      // Check for a legacy Homebrew database first (macOS only)
      const isMac = typeof navigator !== 'undefined' &&
        navigator.userAgent?.toLowerCase().includes('mac');

      if (isMac) {
        const homebrewDbPath = '/usr/local/var/meetily/meeting_minutes.db';
        try {
          const homebrewCheck = await invoke<{ exists: boolean; size: number } | null>(
            'check_homebrew_database',
            { path: homebrewDbPath }
          );

          if (homebrewCheck?.exists) {
            console.log('[OnboardingContext] Found Homebrew database, importing');
            await invoke('import_and_initialize_database', { legacyDbPath: homebrewDbPath });
            setDatabaseExists(true);
            return;
          }
        } catch (e) {
          console.log('[OnboardingContext] Homebrew check failed, continuing:', e);
        }
      }

      // Check default legacy database location
      try {
        const legacyPath = await invoke<string | null>('check_default_legacy_database');
        if (legacyPath) {
          console.log('[OnboardingContext] Found legacy database, importing');
          await invoke('import_and_initialize_database', { legacyDbPath: legacyPath });
          setDatabaseExists(true);
          return;
        }
      } catch (e) {
        console.log('[OnboardingContext] Legacy check failed, continuing:', e);
      }

      // No legacy database found - initialize fresh
      console.log('[OnboardingContext] No legacy database found, initializing fresh');
      await invoke('initialize_fresh_database');
      setDatabaseExists(true);
    } catch (error) {
      console.error('[OnboardingContext] Database initialization failed:', error);
      // Don't throw - database init failure shouldn't block onboarding
    }
  };

  const isCompletingRef = useRef(false);

  // Auto-save on state change (debounced)
  useEffect(() => {
    if (saveTimeoutRef.current) clearTimeout(saveTimeoutRef.current);

    // Don't auto-save if completed (to avoid overwriting completion status)
    // Also don't auto-save if we are currently in the process of completing
    if (completed || isCompletingRef.current) return;

    saveTimeoutRef.current = setTimeout(() => {
      saveOnboardingStatus();
    }, 1000);

    return () => {
      if (saveTimeoutRef.current) clearTimeout(saveTimeoutRef.current);
    };
  }, [currentStep, transcriptEngineDownloaded, summaryModelDownloaded, selectedSummaryModel,
      summaryModelSkipped, selectedTranscriptProvider, selectedTranscriptModel, completed]);

  // Load status on mount and initialize database
  useEffect(() => {
    loadOnboardingStatus();
    checkDatabaseStatus();
    initializeDatabase();
  }, []);

  // Listen to Parakeet download progress
  useEffect(() => {
    const unlistenProgress = listen<ParakeetDownloadProgressEvent>(
      'parakeet-model-download-progress',
      (event) => {
        const { modelName, progress, downloaded_mb, total_mb, speed_mbps, status } = event.payload;
        if (selectedTranscriptProvider === 'parakeet' && modelName === selectedTranscriptModel) {
          if (status === 'cancelled') {
            setIsBackgroundDownloading(false);
            setTranscriptEngineDownloaded(false);
            setTranscriptEngineProgress(0);
            setTranscriptEngineProgressInfo({ percent: 0, downloadedMb: 0, totalMb: 0, speedMbps: 0 });
            return;
          }

          setTranscriptEngineProgress(progress);
          setTranscriptEngineProgressInfo({
            percent: progress,
            downloadedMb: downloaded_mb ?? 0,
            totalMb: total_mb ?? 0,
            speedMbps: speed_mbps ?? 0,
          });

          if (status === 'completed' || progress >= 100) {
            setTranscriptEngineDownloaded(true);
          }
        }
      }
    );

    const unlistenComplete = listen<{ modelName: string }>(
      'parakeet-model-download-complete',
      (event) => {
        const { modelName } = event.payload;
        if (selectedTranscriptProvider === 'parakeet' && modelName === selectedTranscriptModel) {
          setTranscriptEngineDownloaded(true);
          setTranscriptEngineProgress(100);
        }
      }
    );

    const unlistenError = listen<{ modelName: string; error: string }>(
      'parakeet-model-download-error',
      (event) => {
        const { modelName } = event.payload;
        if (selectedTranscriptProvider === 'parakeet' && modelName === selectedTranscriptModel) {
          console.error('Parakeet download error:', event.payload.error);
        }
      }
    );

    return () => {
      unlistenProgress.then(fn => fn());
      unlistenComplete.then(fn => fn());
      unlistenError.then(fn => fn());
    };
  }, [selectedTranscriptProvider, selectedTranscriptModel]);

  // Listen to Whisper download progress
  useEffect(() => {
    const unlistenProgress = listen<{ modelName: string; progress: number }>(
      'model-download-progress',
      (event) => {
        const { modelName, progress } = event.payload;
        if (selectedTranscriptProvider === 'localWhisper' && modelName === selectedTranscriptModel) {
          setTranscriptEngineProgress(progress);
          setTranscriptEngineProgressInfo({ percent: progress, downloadedMb: 0, totalMb: 0, speedMbps: 0 });

          if (progress >= 100) {
            setTranscriptEngineDownloaded(true);
          }
        }
      }
    );

    const unlistenComplete = listen<{ modelName: string }>(
      'model-download-complete',
      (event) => {
        if (selectedTranscriptProvider === 'localWhisper' && event.payload.modelName === selectedTranscriptModel) {
          setTranscriptEngineDownloaded(true);
          setTranscriptEngineProgress(100);
        }
      }
    );

    const unlistenError = listen<{ modelName: string; error: string }>(
      'model-download-error',
      (event) => {
        if (selectedTranscriptProvider === 'localWhisper' && event.payload.modelName === selectedTranscriptModel) {
          console.error('Whisper download error:', event.payload.error);
        }
      }
    );

    return () => {
      unlistenProgress.then(fn => fn());
      unlistenComplete.then(fn => fn());
      unlistenError.then(fn => fn());
    };
  }, [selectedTranscriptProvider, selectedTranscriptModel]);

  // Listen summary model (Built-in AI) download progress
  useEffect(() => {
    const unlisten = listen<{
      model: string;
      progress: number;
      downloaded_mb?: number;
      total_mb?: number;
      speed_mbps?: number;
      status: string;
    }>(
      'builtin-ai-download-progress',
      (event) => {
        const { model, progress, downloaded_mb, total_mb, speed_mbps, status } = event.payload;
        if (selectedSummaryModel && model === selectedSummaryModel) {
          setSummaryModelProgress(progress);
          setSummaryModelProgressInfo({
            percent: progress,
            downloadedMb: downloaded_mb ?? 0,
            totalMb: total_mb ?? 0,
            speedMbps: speed_mbps ?? 0,
          });
          if (status === 'completed' || progress >= 100) {
            setSummaryModelDownloaded(true);
          }
        }
      }
    );

    return () => {
      unlisten.then(fn => fn());
    };
  }, [selectedSummaryModel]);

  const checkDatabaseStatus = async () => {
    try {
      const isFirstLaunch = await invoke<boolean>('check_first_launch');
      setDatabaseExists(!isFirstLaunch);
      console.log('[OnboardingContext] Database exists:', !isFirstLaunch);
    } catch (error) {
      console.error('[OnboardingContext] Failed to check database status:', error);
    }
  };

  const loadOnboardingStatus = async () => {
    try {
      const status = await invoke<OnboardingStatus | null>('get_onboarding_status');
      console.log('[OnboardingContext] Loaded status:', status);

      if (!status) {
        await initializeSummaryModelSelection();
        await initializeTranscriptEngineSelection();
        return;
      }

      if (status.completed) {
        setCompleted(true);
        setCurrentStep(status.current_step);

        setTranscriptEngineDownloaded(status.model_status.parakeet === 'downloaded');
        setSummaryModelDownloaded(status.model_status.summary === 'downloaded');
        setSummaryModelSkipped(status.model_status.summary === 'skipped');
        if (status.model_status.selected_summary_model) {
          setSelectedSummaryModel(status.model_status.selected_summary_model);
        }
        if (status.model_status.selected_transcript_provider) {
          setSelectedTranscriptProviderState(status.model_status.selected_transcript_provider as TranscriptProvider);
        }
        if (status.model_status.selected_transcript_model) {
          setSelectedTranscriptModel(status.model_status.selected_transcript_model);
        }

        console.log('[OnboardingContext] Onboarding already completed');
        return;
      }

      // Onboarding was started but not finished - verify actual model state before resuming
      const verifiedStatus = await verifyModelStatus(status);

      setCurrentStep(verifiedStatus.currentStep);
      setCompleted(verifiedStatus.completed);
      setTranscriptEngineDownloaded(verifiedStatus.transcriptEngineDownloaded);
      setSummaryModelDownloaded(verifiedStatus.summaryModelDownloaded);
      setSummaryModelSkipped(verifiedStatus.summaryModelSkipped);
      setSelectedTranscriptProviderState(verifiedStatus.transcriptProvider);
      setSelectedTranscriptModel(verifiedStatus.transcriptModel);
      if (verifiedStatus.selectedSummaryModel) {
        setSelectedSummaryModel(verifiedStatus.selectedSummaryModel);
      }

      console.log('[OnboardingContext] Verified status:', verifiedStatus);

      // Check if any downloads are active to restore isBackgroundDownloading state
      await checkActiveDownloads();
    } catch (error) {
      console.error('[OnboardingContext] Failed to load onboarding status:', error);
    }
  };

  // Verify models actually exist on disk, not just trust saved JSON
  const verifyModelStatus = async (savedStatus: OnboardingStatus) => {
    let summaryModelDownloaded = false;
    let selectedSummaryModel = '';
    const summaryModelSkipped = savedStatus.model_status.summary === 'skipped';

    // Verify selected/recommended transcript engine exists on disk.
    let transcriptProvider: TranscriptProvider = 'parakeet';
    let transcriptModel = PARAKEET_MODEL;
    let transcriptEngineDownloaded = false;
    try {
      const recommendation = await invoke<{ provider: string; model: string }>(
        'api_get_recommended_transcript_engine'
      );
      const recProvider: TranscriptProvider = recommendation.provider === 'localWhisper' ? 'localWhisper' : 'parakeet';
      setRecommendedTranscriptProvider(recProvider);
      setRecommendedTranscriptModel(recommendation.model);

      transcriptProvider = (savedStatus.model_status.selected_transcript_provider as TranscriptProvider) || recProvider;
      transcriptModel = savedStatus.model_status.selected_transcript_model ||
        (transcriptProvider === recProvider ? recommendation.model : defaultModelForProvider(transcriptProvider));

      transcriptEngineDownloaded = await checkTranscriptEngineDownloaded(transcriptProvider, transcriptModel);
      console.log('[OnboardingContext] Transcript engine verified on disk:', transcriptEngineDownloaded, transcriptProvider, transcriptModel);
    } catch (error) {
      console.warn('[OnboardingContext] Failed to verify transcript engine:', error);
    }

    // Verify selected/recommended Summary model exists on disk.
    try {
      const recommendedModel = await invoke<string>('builtin_ai_get_recommended_model');
      setRecommendedSummaryModel(recommendedModel);

      if (summaryModelSkipped) {
        // User explicitly skipped this during onboarding - don't fall back to the recommendation.
        console.log('[OnboardingContext] Summary model was skipped, leaving unselected');
      } else {
        const savedSelectedModel = savedStatus.model_status.selected_summary_model || '';
        const modelToCheck = savedSelectedModel || recommendedModel;
        const selectedModelReady = await invoke<boolean>('builtin_ai_is_model_ready', {
          modelName: modelToCheck,
          refresh: true,
        });
        const resolved = resolveOnboardingSummaryModelStatus({
          selectedModel: savedSelectedModel,
          recommendedModel,
          selectedModelReady,
        });
        selectedSummaryModel = resolved.selectedSummaryModel;
        summaryModelDownloaded = resolved.summaryModelDownloaded;
        console.log('[OnboardingContext] Summary model verified on disk:', summaryModelDownloaded);
      }
    } catch (error) {
      console.warn('[OnboardingContext] Failed to verify summary model:', error);
    }

    // Steps: 1: Welcome, 2: Setup Overview, 3: Transcription Engine, 4: Summary Model,
    // 5: Download Progress, 6: Permissions (macOS)
    let currentStep = savedStatus.current_step;
    const completed = savedStatus.completed;

    if (currentStep > 6) {
      currentStep = 5; // Go to download progress step
    }

    return {
      currentStep,
      completed,
      transcriptProvider,
      transcriptModel,
      transcriptEngineDownloaded,
      summaryModelDownloaded,
      summaryModelSkipped,
      selectedSummaryModel,
    };
  };

  const saveOnboardingStatus = async () => {
    // Safety check: if we are in process of completing, DO NOT save.
    // This prevents a race condition where a download completion event triggers a save
    // that overwrites the "completed" status set by completeOnboarding
    if (isCompletingRef.current) {
      console.log('[OnboardingContext] Skipping saveOnboardingStatus because completion is in progress');
      return;
    }

    try {
      await invoke('save_onboarding_status_cmd', {
        status: {
          version: '1.0',
          completed: completed,
          current_step: currentStep,
          model_status: {
            parakeet: transcriptEngineDownloaded ? 'downloaded' : 'not_downloaded',
            summary: summaryModelSkipped ? 'skipped' : summaryModelDownloaded ? 'downloaded' : 'not_downloaded',
            selected_summary_model: selectedSummaryModel || undefined,
            selected_transcript_provider: selectedTranscriptProvider || undefined,
            selected_transcript_model: selectedTranscriptModel || undefined,
          },
          last_updated: new Date().toISOString(),
        },
      });
    } catch (error) {
      console.error('[OnboardingContext] Failed to save onboarding status:', error);
    }
  };

  const completeOnboarding = async () => {
    try {
      // Set completion flag to prevent race conditions with auto-save
      isCompletingRef.current = true;

      // Clear any pending auto-saves
      if (saveTimeoutRef.current) {
        clearTimeout(saveTimeoutRef.current);
        saveTimeoutRef.current = undefined;
      }

      let modelToSave: string | null = selectedSummaryModel || null;
      if (!summaryModelSkipped) {
        if (!modelToSave) {
          modelToSave = await invoke<string>('builtin_ai_get_recommended_model');
          setSelectedSummaryModel(modelToSave);
        }

        const selectedModelReady = await invoke<boolean>('builtin_ai_is_model_ready', {
          modelName: modelToSave,
          refresh: true,
        });
        setSummaryModelDownloaded(selectedModelReady);
        if (!selectedModelReady) {
          requestSummaryModelDownload(modelToSave);
        }
      } else {
        modelToSave = null;
      }

      let transcriptProviderToSave = selectedTranscriptProvider;
      let transcriptModelToSave = selectedTranscriptModel;
      if (!transcriptProviderToSave || !transcriptModelToSave) {
        const initialized = await initializeTranscriptEngineSelection();
        transcriptProviderToSave = initialized?.provider || 'parakeet';
        transcriptModelToSave = initialized?.model || PARAKEET_MODEL;
      }

      // Onboarding uses builtin-ai for summaries (unless skipped) and the user's chosen transcript engine
      await invoke('complete_onboarding', {
        model: modelToSave,
        transcriptProvider: transcriptProviderToSave,
        transcriptModel: transcriptModelToSave,
      });

      setCompleted(true);
      console.log('[OnboardingContext] Onboarding completed successfully');
    } catch (error) {
      isCompletingRef.current = false;
      console.error('[OnboardingContext] Failed to complete onboarding:', error);
      throw error; // Re-throw so PermissionsStep/DownloadProgressStep can handle it
    }
  };

  const startBackgroundDownloads = async ({
    includeTranscriptEngine,
    transcriptProvider,
    transcriptModel,
    includeSummary,
    summaryModel,
  }: StartBackgroundDownloadsOptions) => {
    console.log('[OnboardingContext] startBackgroundDownloads:', {
      includeTranscriptEngine,
      transcriptProvider,
      transcriptModel,
      includeSummary,
      summaryModel,
    });

    try {
      const shouldStartTranscriptEngine =
        includeTranscriptEngine && !transcriptEngineDownloaded && !!transcriptProvider && !!transcriptModel;
      const shouldStartSummary = includeSummary && !summaryModelDownloaded && !!summaryModel;

      if (!shouldStartTranscriptEngine && !shouldStartSummary) {
        if (includeSummary && !summaryModelDownloaded && !summaryModel) {
          console.warn('[OnboardingContext] Summary Model download skipped until recommendation is loaded');
        }
        return;
      }

      setIsBackgroundDownloading(true);

      // Start the transcription engine download first (speech recognition - always required)
      if (shouldStartTranscriptEngine) {
        if (transcriptProvider === 'parakeet') {
          console.log('[OnboardingContext] Starting Parakeet download');
          invoke('parakeet_download_model', { modelName: transcriptModel })
            .catch(err => console.error('[OnboardingContext] Parakeet download failed:', err));
        } else {
          console.log('[OnboardingContext] Starting Whisper download');
          invoke('whisper_init')
            .then(() => invoke('whisper_download_model', { modelName: transcriptModel }))
            .catch(err => console.error('[OnboardingContext] Whisper download failed:', err));
        }
      }

      // Start selected Summary Model download immediately so completion cannot race the request.
      if (shouldStartSummary && summaryModel) {
        requestSummaryModelDownload(summaryModel);
      }
    } catch (error) {
      console.error('[OnboardingContext] Failed to start background downloads:', error);
      setIsBackgroundDownloading(false);
      throw error;
    }
  };

  // Check if any models are currently downloading (for re-entry)
  const checkActiveDownloads = async () => {
    try {
      const models = await invoke<any[]>('parakeet_get_available_models');
      const isDownloading = models.some(m => m.status && (typeof m.status === 'object' ? 'Downloading' in m.status : m.status === 'Downloading'));

      if (isDownloading) {
        console.log('[OnboardingContext] Detected active background downloads on mount');
        setIsBackgroundDownloading(true);
      }
    } catch (error) {
      console.warn('[OnboardingContext] Failed to check active downloads:', error);
    }
  };

  const retryTranscriptEngineDownload = async () => {
    console.log('[OnboardingContext] Retrying transcript engine download');
    const provider = selectedTranscriptProvider || 'parakeet';
    const model = selectedTranscriptModel || defaultModelForProvider(provider);
    try {
      if (provider === 'parakeet') {
        await invoke('parakeet_retry_download', { modelName: model });
      } else {
        await invoke('whisper_init');
        await invoke('whisper_download_model', { modelName: model });
      }
    } catch (error) {
      console.error('[OnboardingContext] Retry failed:', error);
      throw error;
    }
  };

  const setPermissionStatus = useCallback((permission: keyof OnboardingPermissions, status: PermissionStatus) => {
    setPermissions((prev: OnboardingPermissions) => ({
      ...prev,
      [permission]: status,
    }));
  }, []);

  const goToStep = useCallback((step: number) => {
    setCurrentStep(Math.max(1, Math.min(step, 6)));
  }, []);

  const goNext = useCallback(() => {
    setCurrentStep((prev: number) => {
      const next = prev + 1;
      // Don't go past step 6
      return Math.min(next, 6);
    });
  }, []);

  const goPrevious = useCallback(() => {
    setCurrentStep((prev: number) => {
      const previous = prev - 1;
      // Don't go below step 1
      return Math.max(previous, 1);
    });
  }, []);

  return (
    <OnboardingContext.Provider
      value={{
        currentStep,
        transcriptEngineDownloaded,
        transcriptEngineProgress,
        transcriptEngineProgressInfo,
        recommendedTranscriptProvider,
        recommendedTranscriptModel,
        selectedTranscriptProvider,
        selectedTranscriptModel,
        summaryModelDownloaded,
        summaryModelProgress,
        summaryModelProgressInfo,
        selectedSummaryModel,
        recommendedSummaryModel,
        summaryModelSkipped,
        databaseExists,
        isBackgroundDownloading,
        permissions,
        permissionsSkipped,
        goToStep,
        goNext,
        goPrevious,
        setTranscriptEngineDownloaded,
        setSelectedTranscriptProvider,
        setSummaryModelDownloaded,
        setSelectedSummaryModel,
        setSummaryModelSkipped,
        setDatabaseExists,
        setPermissionStatus,
        setPermissionsSkipped,
        completeOnboarding,
        initializeDatabase,
        startBackgroundDownloads,
        retryTranscriptEngineDownload,
      }}
    >
      {children}
    </OnboardingContext.Provider>
  );
}

export function useOnboarding() {
  const context = useContext(OnboardingContext);
  if (!context) {
    throw new Error('useOnboarding must be used within OnboardingProvider');
  }
  return context;
}
