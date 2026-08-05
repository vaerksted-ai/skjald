"use client";

import { useMemo, useRef, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Save, Loader2, X, CalendarDays } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { EditableTitle } from '@/components/EditableTitle';
import { TranscriptEditorView, TranscriptEditorViewRef } from './TranscriptEditorView';
import { useTranscriptEditing } from '@/hooks/meeting-details/useTranscriptEditing';
import { useCalendarAttendees } from '@/hooks/meeting-details/useCalendarAttendees';
import { useAutoApplyCalendarNames } from '@/hooks/meeting-details/useAutoApplyCalendarNames';

// Mirrors the fixed "Me" pseudo-speaker id (database/repositories/speaker.rs::ME_SPEAKER_ID) --
// that badge never gets calendar suggestions, it's already resolved.
const ME_SPEAKER_ID = 'speaker-me';

interface TranscriptPanelProps {
  meetingId: string;
  onRefetchTranscripts?: () => Promise<void>;
  onClose: () => void;
}

export function TranscriptPanel({ meetingId, onRefetchTranscripts, onClose }: TranscriptPanelProps) {
  const { transcripts, isLoading, isSaving, handleSaveSegments, handleRenameSpeaker } = useTranscriptEditing({
    meetingId,
    onRefetchTranscripts,
  });
  const { suggestions } = useCalendarAttendees(meetingId);
  const [isDirty, setIsDirty] = useState(false);
  const editorRef = useRef<TranscriptEditorViewRef>(null);

  const speakers = useMemo(
    () => [...new Map(
      transcripts.filter(t => t.speaker_id).map(t => [t.speaker_id as string, t.speaker_name || ''])
    ).entries()],
    [transcripts]
  );
  useAutoApplyCalendarNames({ speakers, suggestions, onRenameSpeaker: handleRenameSpeaker });
  const [editingSpeakerId, setEditingSpeakerId] = useState<string | null>(null);
  const [speakerDraft, setSpeakerDraft] = useState('');

  const handleSaveClick = async () => {
    Analytics.trackButtonClick('save_transcript', 'meeting_details');
    await editorRef.current?.saveEdits();
  };

  return (
    <div className="flex w-full h-full min-w-0 bg-background flex-col relative">
      <TooltipProvider>
        <div className="flex h-[62px] shrink-0 items-center justify-between gap-2 border-b border-border/60 bg-background/80 px-6 backdrop-blur-xl">
          <div className="flex items-center gap-2 min-w-0 flex-wrap">
            <span className="mono-label !text-[10px] text-muted-foreground shrink-0">Transcript</span>
            {speakers.map(([speakerId, name]) => (
              <div key={speakerId} className="inline-flex items-center gap-1 rounded-full border border-border/60 bg-muted/50 px-2.5 py-1">
                <EditableTitle
                  title={editingSpeakerId === speakerId ? speakerDraft : name}
                  isEditing={editingSpeakerId === speakerId}
                  onStartEditing={() => {
                    setEditingSpeakerId(speakerId);
                    setSpeakerDraft(name);
                  }}
                  onFinishEditing={() => {
                    setEditingSpeakerId(null);
                    if (speakerDraft.trim() && speakerDraft.trim() !== name) {
                      handleRenameSpeaker(speakerId, speakerDraft);
                    }
                  }}
                  onChange={setSpeakerDraft}
                  sizeClassName="mono-label !text-[10px] font-medium"
                />
                {speakerId !== ME_SPEAKER_ID && !!suggestions?.attendees.length && (
                  <Popover>
                    <Tooltip>
                      <TooltipTrigger asChild>
                        <PopoverTrigger asChild>
                          <button
                            type="button"
                            className="p-1 rounded hover:bg-muted text-muted-foreground"
                            aria-label="Suggest name from calendar"
                          >
                            <CalendarDays size={14} />
                          </button>
                        </PopoverTrigger>
                      </TooltipTrigger>
                      <TooltipContent>
                        <p>Suggest name from &quot;{suggestions.event_summary}&quot;</p>
                      </TooltipContent>
                    </Tooltip>
                    <PopoverContent className="w-56 p-1" align="start">
                      {suggestions.attendees.map(attendee => (
                        <button
                          key={attendee.email}
                          type="button"
                          className="w-full text-left text-sm px-2 py-1.5 rounded hover:bg-muted"
                          onClick={() => handleRenameSpeaker(speakerId, attendee.name)}
                        >
                          <div className="font-medium text-foreground">{attendee.name}</div>
                          <div className="text-xs text-muted-foreground truncate">{attendee.email}</div>
                        </button>
                      ))}
                    </PopoverContent>
                  </Popover>
                )}
              </div>
            ))}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className={`h-9 w-9 rounded-xl border border-border/60 bg-card/60 shadow-inner hover:bg-muted ${isDirty ? 'text-accent' : ''}`}
                  aria-label={isSaving ? 'Saving' : 'Save Transcript'}
                  onClick={handleSaveClick}
                  disabled={isSaving || !isDirty}
                >
                  {isSaving ? <Loader2 className="animate-spin" /> : <Save size={16} />}
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                <p>{isSaving ? 'Saving...' : 'Save Transcript'}</p>
              </TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-9 w-9 rounded-xl border border-border/60 bg-card/60 shadow-inner hover:bg-muted"
                  aria-label="Close Transcript"
                  onClick={onClose}
                >
                  <X size={16} />
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                <p>Close Transcript</p>
              </TooltipContent>
            </Tooltip>
          </div>
        </div>
      </TooltipProvider>

      <div className="flex-1 overflow-y-auto">
        {isLoading ? (
          <div className="flex items-center justify-center h-full text-sm text-muted-foreground">
            Loading transcript...
          </div>
        ) : (
          <TranscriptEditorView
            ref={editorRef}
            transcripts={transcripts}
            onSaveSegments={handleSaveSegments}
            onDirtyChange={setIsDirty}
          />
        )}
      </div>
    </div>
  );
}
