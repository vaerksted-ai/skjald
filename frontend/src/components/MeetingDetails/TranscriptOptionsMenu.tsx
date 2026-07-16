"use client";

import { useState, useCallback } from 'react';
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { MoreVertical, Copy, FolderOpen, RefreshCw, FileText, EyeOff } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { RetranscribeDialog } from './RetranscribeDialog';
import { useConfig } from '@/contexts/ConfigContext';

interface TranscriptOptionsMenuProps {
  transcriptCount: number;
  onCopyTranscript: () => void;
  onOpenMeetingFolder: () => Promise<void>;
  meetingId?: string;
  meetingFolderPath?: string | null;
  onRefetchTranscripts?: () => Promise<void>;
  showTranscript: boolean;
  onToggleTranscript: () => void;
}

export function TranscriptOptionsMenu({
  transcriptCount,
  onCopyTranscript,
  onOpenMeetingFolder,
  meetingId,
  meetingFolderPath,
  onRefetchTranscripts,
  showTranscript,
  onToggleTranscript,
}: TranscriptOptionsMenuProps) {
  const { betaFeatures } = useConfig();
  const [showRetranscribeDialog, setShowRetranscribeDialog] = useState(false);

  const handleRetranscribeComplete = useCallback(async () => {
    if (onRefetchTranscripts) {
      await onRefetchTranscripts();
    }
  }, [onRefetchTranscripts]);

  return (
    <TooltipProvider>
      <DropdownMenu>
        <Tooltip>
          <TooltipTrigger asChild>
            <DropdownMenuTrigger asChild>
              <Button
                variant="outline"
                size="icon"
                aria-label="Transcript options"
              >
                <MoreVertical />
              </Button>
            </DropdownMenuTrigger>
          </TooltipTrigger>
          <TooltipContent>
            <p>Transcript options</p>
          </TooltipContent>
        </Tooltip>
        <DropdownMenuContent align="end">
          <DropdownMenuItem
            onClick={() => {
              Analytics.trackButtonClick('open_recording_folder', 'meeting_details');
              onOpenMeetingFolder();
            }}
          >
            <FolderOpen className="h-4 w-4" />
            Open Recording Folder
          </DropdownMenuItem>

          {betaFeatures.importAndRetranscribe && meetingId && meetingFolderPath && (
            <DropdownMenuItem
              onClick={() => {
                Analytics.trackButtonClick('enhance_transcript', 'meeting_details');
                setShowRetranscribeDialog(true);
              }}
            >
              <RefreshCw className="h-4 w-4" />
              Retranscribe
            </DropdownMenuItem>
          )}

          <DropdownMenuItem
            onClick={() => {
              Analytics.trackButtonClick('copy_transcript', 'meeting_details');
              onCopyTranscript();
            }}
            disabled={transcriptCount === 0}
          >
            <Copy className="h-4 w-4" />
            Copy Transcript
          </DropdownMenuItem>

          <DropdownMenuItem
            onClick={() => {
              Analytics.trackButtonClick(showTranscript ? 'hide_transcript' : 'view_transcript', 'meeting_details');
              onToggleTranscript();
            }}
          >
            {showTranscript ? <EyeOff className="h-4 w-4" /> : <FileText className="h-4 w-4" />}
            {showTranscript ? 'Hide Transcript' : 'View Transcript'}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>

      {betaFeatures.importAndRetranscribe && meetingId && meetingFolderPath && (
        <RetranscribeDialog
          open={showRetranscribeDialog}
          onOpenChange={setShowRetranscribeDialog}
          meetingId={meetingId}
          meetingFolderPath={meetingFolderPath}
          onComplete={handleRetranscribeComplete}
        />
      )}
    </TooltipProvider>
  );
}
