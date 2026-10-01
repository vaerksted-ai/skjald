import { LanguageSelection } from "@/components/LanguageSelection";
import { TranscriptSettings } from "@/components/TranscriptSettings";
import { AlertCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { useConfig } from "@/contexts/ConfigContext";
import { useRecordingState } from "@/contexts/RecordingStateContext";

type modalType = "languageSettings" | "modelSelector" | "errorAlert" | "chunkDropWarning";

/**
 * SettingsModals Component
 *
 * All settings modals consolidated into a single component.
 * Uses ConfigContext and RecordingStateContext internally - no prop drilling needed!
 */

interface SettingsModalsProps {
  modals: {
    languageSettings: boolean;
    modelSelector: boolean;
    errorAlert: boolean;
    chunkDropWarning: boolean;
  };
  messages: {
    errorAlert: string;
    chunkDropWarning: string;
    modelSelector: string;
  };
  onClose: (name: modalType) => void;
}

export function SettingsModals({
  modals,
  messages,
  onClose,
}: SettingsModalsProps) {
  // Contexts
  const {
    selectedLanguage,
    setSelectedLanguage,
    transcriptModelConfig,
    setTranscriptModelConfig,
    showConfidenceIndicator,
    toggleConfidenceIndicator,
  } = useConfig();

  const { isRecording } = useRecordingState();

  const closeWith = (name: modalType) => (open: boolean) => {
    if (!open) onClose(name);
  };

  return <>
    {/* Language Settings Modal */}
    <Dialog open={modals.languageSettings} onOpenChange={closeWith('languageSettings')}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>Language Settings</DialogTitle>
          <DialogDescription className="sr-only">Choose the language Skjald listens for.</DialogDescription>
        </DialogHeader>

        <LanguageSelection
          selectedLanguage={selectedLanguage}
          onLanguageChange={setSelectedLanguage}
          disabled={isRecording}
          provider={transcriptModelConfig.provider}
        />

        <DialogFooter>
          <Button onClick={() => onClose('languageSettings')}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Model Selection Modal */}
    <Dialog open={modals.modelSelector} onOpenChange={closeWith('modelSelector')}>
      <DialogContent className="flex max-h-[90vh] max-w-4xl flex-col gap-0 overflow-hidden p-0">
        {/* Fixed Header */}
        <DialogHeader className="border-b border-hairline p-[26px] pb-4">
          <DialogTitle>
            {messages.modelSelector ? 'Speech Recognition Setup Required' : 'Transcription Model Settings'}
          </DialogTitle>
          <DialogDescription className="sr-only">Pick the model that turns speech into text.</DialogDescription>
        </DialogHeader>

        {/* Scrollable Content */}
        <div className="flex-1 overflow-y-auto px-[26px] pb-6 pt-4">
          <TranscriptSettings
            transcriptModelConfig={transcriptModelConfig}
            setTranscriptModelConfig={setTranscriptModelConfig}
            onModelSelect={() => onClose('modelSelector')}
          />
        </div>

        {/* Fixed Footer */}
        <DialogFooter className="flex-row items-center justify-between gap-4 border-t border-hairline p-[26px] pt-4 sm:justify-between">
          {/* Confidence Indicator Toggle */}
          <div className="flex items-center gap-3">
            <Switch
              size="md"
              id="confidence-indicators"
              checked={showConfidenceIndicator}
              onCheckedChange={toggleConfidenceIndicator}
            />
            <div>
              <label htmlFor="confidence-indicators" className="block text-sm font-semibold text-ink">
                Show Confidence Indicators
              </label>
              <p className="text-xs text-ink-secondary">Display colored dots showing transcription confidence quality</p>
            </div>
          </div>

          <Button variant="outline" onClick={() => onClose('modelSelector')}>
            {messages.modelSelector ? 'Cancel' : 'Done'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Error Alert Modal */}
    <Dialog open={modals.errorAlert} onOpenChange={closeWith('errorAlert')}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2.5">
            <AlertCircle aria-hidden className="h-5 w-5 shrink-0 text-signal" />
            Recording Stopped
          </DialogTitle>
          <DialogDescription>{messages.errorAlert}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={() => onClose('errorAlert')}>Dismiss</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    {/* Chunk Drop Warning Modal */}
    <Dialog open={modals.chunkDropWarning} onOpenChange={closeWith('chunkDropWarning')}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2.5">
            <AlertCircle aria-hidden className="h-5 w-5 shrink-0 text-accent" />
            Transcription Performance Warning
          </DialogTitle>
          <DialogDescription>{messages.chunkDropWarning}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={() => onClose('chunkDropWarning')}>Dismiss</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </>
}
