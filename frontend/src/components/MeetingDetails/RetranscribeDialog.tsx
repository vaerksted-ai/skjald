import React, { useEffect, useMemo, useRef, useState } from 'react';
import { RefreshCw, Globe, Cpu } from 'lucide-react';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog';
import { Button } from '../ui/button';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../ui/select';
import { useConfig } from '@/contexts/ConfigContext';
import { WHISPER_LANGUAGES, sortLanguagesWithPriority } from '@/components/LanguageSelection';
import { useTranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';
import { useTranscriptionModels, ModelOption } from '@/hooks/useTranscriptionModels';

interface RetranscribeDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  meetingFolderPath: string | null;
  // Whether a retranscription (started from here or elsewhere, e.g. the quick-select
  // language submenu) is currently running in the background. Only one can run at a time.
  isProcessing: boolean;
  onStart: (opts: { language: string | null; model: string | null; provider: string | null }) => Promise<boolean>;
  // Pre-selects the language when the dialog opens (e.g. picked from the Retranscribe
  // quick-select submenu in MeetingOptionsMenu) instead of falling back to the app's
  // currently active transcription language.
  initialLanguage?: string | null;
}

export function RetranscribeDialog({
  open,
  onOpenChange,
  meetingFolderPath,
  isProcessing,
  onStart,
  initialLanguage,
}: RetranscribeDialogProps) {
  const { selectedLanguage, transcriptModelConfig } = useConfig();
  const { default_language: defaultLanguage, quick_select_languages: quickSelectLanguages } =
    useTranscriptLanguagePreferences();
  const [selectedLang, setSelectedLang] = useState(initialLanguage ?? selectedLanguage ?? 'auto');

  // Use centralized model fetching hook
  const {
    availableModels,
    selectedModelKey,
    setSelectedModelKey,
    loadingModels,
    fetchModels,
    resetSelection,
  } = useTranscriptionModels(transcriptModelConfig);

  // Helper to get selected model details (memoized)
  const selectedModelDetails = useMemo((): ModelOption | undefined => {
    if (!selectedModelKey) return undefined;
    const colonIndex = selectedModelKey.indexOf(':');
    if (colonIndex === -1) return undefined;
    const provider = selectedModelKey.slice(0, colonIndex);
    const name = selectedModelKey.slice(colonIndex + 1);
    return availableModels.find(m => m.provider === provider && m.name === name);
  }, [selectedModelKey, availableModels]);
  const isParakeetModel = selectedModelDetails?.provider === 'parakeet';

  useEffect(() => {
    if (isParakeetModel && selectedLang !== 'auto') {
      setSelectedLang('auto');
    }
  }, [isParakeetModel, selectedLang]);

  // Track previous open state to only reset on closed→open transition
  const prevOpenRef = useRef(false);
  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;

    if (open && !wasOpen) {
      resetSelection();
      setSelectedLang(initialLanguage ?? selectedLanguage ?? 'auto');
      fetchModels();
    }
  }, [open, initialLanguage, selectedLanguage, fetchModels]);

  const handleStartRetranscription = async () => {
    if (!meetingFolderPath) return;

    const languageToSend = isParakeetModel ? null : selectedLang === 'auto' ? null : selectedLang;
    const started = await onStart({
      language: languageToSend,
      model: selectedModelDetails?.name || null,
      provider: selectedModelDetails?.provider || null,
    });

    // Retranscription now runs in the background (see the header status indicator), so the
    // dialog just kicks it off and gets out of the way instead of blocking on progress.
    if (started) {
      onOpenChange(false);
    }
  };

  // Auto/auto-translate stay pinned first (as before), then the default + quick-select
  // languages from Settings are pinned next so the common choices sit at the top of the
  // list, with the rest of Whisper's supported languages alphabetically after them.
  const priorityLanguageCodes = [defaultLanguage, ...quickSelectLanguages].filter(Boolean);
  const languageOptions = [
    ...WHISPER_LANGUAGES.filter((lang) => lang.code === 'auto' || lang.code === 'auto-translate'),
    ...sortLanguagesWithPriority(
      WHISPER_LANGUAGES.filter((lang) => lang.code !== 'auto' && lang.code !== 'auto-translate'),
      priorityLanguageCodes
    ),
  ];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-[450px]">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <RefreshCw className="h-5 w-5 text-blue-600" />
            Retranscribe Meeting
          </DialogTitle>
          <DialogDescription>
            Re-process the audio with different language settings and re-identify speakers
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 py-4">
          {!isParakeetModel ? (
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <Globe className="h-4 w-4 text-muted-foreground" />
                <span className="text-sm font-medium">Language</span>
              </div>
              <Select value={selectedLang} onValueChange={setSelectedLang}>
                <SelectTrigger className="w-full">
                  <SelectValue placeholder="Select language" />
                </SelectTrigger>
                <SelectContent className="max-h-60">
                  {languageOptions.map((lang) => (
                    <SelectItem key={lang.code} value={lang.code}>
                      {lang.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <p className="text-xs text-muted-foreground">
                Select a specific language to improve accuracy, or use auto-detect
              </p>
            </div>
          ) : (
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <Globe className="h-4 w-4 text-muted-foreground" />
                <span className="text-sm font-medium">Language</span>
              </div>
              <p className="text-xs text-muted-foreground">
                Language selection isn't supported for Parakeet. It always uses automatic detection.
              </p>
            </div>
          )}

          {availableModels.length > 0 && (
            <div className="space-y-3">
              <div className="flex items-center gap-2">
                <Cpu className="h-4 w-4 text-muted-foreground" />
                <span className="text-sm font-medium">Model</span>
              </div>
              <Select value={selectedModelKey} onValueChange={setSelectedModelKey} disabled={loadingModels}>
                <SelectTrigger className="w-full">
                  <SelectValue placeholder={loadingModels ? "Loading models..." : "Select model"} />
                </SelectTrigger>
                <SelectContent>
                  {availableModels.map((model) => (
                    <SelectItem key={`${model.provider}:${model.name}`} value={`${model.provider}:${model.name}`}>
                      {model.displayName} ({Math.round(model.size_mb)} MB)
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <p className="text-xs text-muted-foreground">
                Choose a transcription model
              </p>
            </div>
          )}

          {isProcessing && (
            <p className="text-xs text-amber-600">
              A retranscription is already running in the background. Wait for it to finish before starting another.
            </p>
          )}
        </div>

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            onClick={handleStartRetranscription}
            className="bg-blue-600 hover:bg-blue-700"
            disabled={!meetingFolderPath || isProcessing}
          >
            <RefreshCw className="h-4 w-4 mr-2" />
            Start Retranscription
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
