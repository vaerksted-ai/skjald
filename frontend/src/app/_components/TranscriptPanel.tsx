import { VirtualizedTranscriptView } from '@/components/VirtualizedTranscriptView';
import { PermissionWarning } from '@/components/PermissionWarning';
import { Button } from '@/components/ui/button';
import { ButtonGroup } from '@/components/ui/button-group';
import { Copy, GlobeIcon } from 'lucide-react';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { ModalType } from '@/hooks/useModalState';
import { useIsLinux } from '@/hooks/usePlatform';
import { useMemo } from 'react';

/**
 * TranscriptPanel Component
 *
 * Tab content showing the live, streaming transcript with controls for
 * copying and language settings. Uses TranscriptContext, ConfigContext,
 * and RecordingStateContext internally.
 */

interface TranscriptPanelProps {
  // indicates stop-processing state for transcripts; derived from backend statuses.
  isProcessingStop: boolean;
  isStopping: boolean;
  showModal: (name: ModalType, message?: string) => void;
}

export function TranscriptPanel({
  isProcessingStop,
  isStopping,
  showModal,
}: TranscriptPanelProps) {
  // Contexts
  const { transcripts, transcriptContainerRef, copyTranscript } = useTranscripts();
  const { transcriptModelConfig } = useConfig();
  const { isRecording, isPaused } = useRecordingState();
  const { checkPermissions, isChecking, hasSystemAudio, hasMicrophone } = usePermissionCheck();
  const isLinux = useIsLinux();

  // Convert transcripts to segments for virtualized view
  const segments = useMemo(() =>
    transcripts.map(t => ({
      id: t.id,
      timestamp: t.audio_start_time ?? 0,
      endTime: t.audio_end_time,
      text: t.text,
      confidence: t.confidence,
    })),
    [transcripts]
  );

  return (
    <div
      ref={transcriptContainerRef}
      className="flex w-full h-full min-w-0 bg-background flex-col relative overflow-y-auto"
    >
      {(transcripts?.length > 0 || transcriptModelConfig.provider === "localWhisper") && (
        <div className="sticky top-0 z-10 bg-background/80 backdrop-blur-xl p-4 border-b border-border/60 flex items-center justify-end">
          <ButtonGroup>
            {transcripts?.length > 0 && (
              <Button
                variant="outline"
                size="sm"
                onClick={copyTranscript}
                title="Copy Transcript"
              >
                <Copy />
                <span className='hidden lg:inline'>
                  Copy
                </span>
              </Button>
            )}
            {transcriptModelConfig.provider === "localWhisper" &&
              <Button
                variant="outline"
                size="sm"
                onClick={() => showModal('languageSettings')}
                title="Language"
              >
                <GlobeIcon />
                <span className='hidden lg:inline'>
                  Language
                </span>
              </Button>
            }
          </ButtonGroup>
        </div>
      )}

      {/* Permission Warning - Not needed on Linux */}
      {!isRecording && !isChecking && !isLinux && (
        <div className="px-4 pt-4">
          <PermissionWarning
            hasMicrophone={hasMicrophone}
            hasSystemAudio={hasSystemAudio}
            onRecheck={checkPermissions}
            isRechecking={isChecking}
          />
        </div>
      )}

      {/* Transcript content */}
      <div className="flex-1 px-4 pb-20">
        <VirtualizedTranscriptView
          segments={segments}
          isRecording={isRecording}
          isPaused={isPaused}
          isProcessing={isProcessingStop}
          isStopping={isStopping}
          enableStreaming={isRecording}
          showConfidence={true}
        />
      </div>
    </div>
  );
}
