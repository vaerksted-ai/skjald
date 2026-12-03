'use client';

import React from 'react';
import { IosTagPicker } from '@/components/ios/session/IosTagPicker';
import type { SessionView } from '@/services/sessionService';
import { CalendarLinkDialog } from './CalendarLinkDialog';
import { ReprocessDialog } from './ReprocessDialog';
import { EditLineDialog } from './EditLineDialog';
import { editTargetFor } from './lineCorrection';
import { LineSpeakerDialog } from './LineSpeakerDialog';
import { NotesTab } from './NotesTab';
import { OutcomeTab } from './OutcomeTab';
import { TranscriptTab } from './TranscriptTab';
import type { useSessionScreen } from './useSessionScreen';

type Screen = ReturnType<typeof useSessionScreen>;

/** The pane for the selected tab. `session` is the loaded one; `desk` is the iPad/Mac size. */
export function SessionPane({ screen, session, desk }: { screen: Screen; session: SessionView; desk: boolean }) {
  switch (screen.tab) {
    case 'transcript':
      return (
        <TranscriptTab
          session={session}
          audio={screen.audio}
          desk={desk}
          focusLineId={screen.focusLine}
          onEditLine={(line) => screen.setEditing(editTargetFor(line))}
          onNameSpeaker={screen.setSpeakerLine}
        />
      );
    case 'notes':
      return <NotesTab session={session} desk={desk} onAdded={screen.load} />;
    default:
      return (
        <OutcomeTab
          session={session}
          desk={desk}
          onJumpTo={screen.jumpTo}
          onWrite={screen.writeOutcome}
          onChanged={screen.load}
          renaming={screen.renaming}
          onRenamingChange={screen.setRenaming}
          onRename={screen.renameMeeting}
        />
      );
  }
}

/** The sheets a session opens over itself: the tag picker and Correct a line. */
export function SessionOverlays({ screen, session }: { screen: Screen; session: SessionView }) {
  return (
    <>
      <IosTagPicker
        open={screen.tagOpen}
        sessionTitle={session.title}
        currentTag={session.tag}
        tags={screen.tags}
        destinations={screen.destinations.map((d) => ({ name: d.name, autoTag: d.auto_tag }))}
        onPick={screen.pickTag}
        onClose={() => screen.setTagOpen(false)}
      />
      <ReprocessDialog
        open={screen.reprocessOpen}
        initialLanguage={screen.reprocessLanguage}
        engineFor={screen.reprocessEngineFor}
        onCancel={() => screen.setReprocessOpen(false)}
        onStart={screen.startReprocess}
      />
      <CalendarLinkDialog open={screen.linkOpen} meetingId={session.id} onClose={() => screen.setLinkOpen(false)} onLinked={screen.load} />
      <LineSpeakerDialog
        session={session}
        line={screen.speakerLine}
        onHear={screen.audio.playFrom}
        onClose={() => screen.setSpeakerLine(null)}
        onChanged={screen.load}
      />
      <EditLineDialog
        meetingId={session.id}
        target={screen.editing}
        speakers={session.speakers}
        onHear={() => screen.editing?.t != null && screen.audio.playFrom(screen.editing.t)}
        onCancel={() => screen.setEditing(null)}
        onSave={(result) => screen.editing && screen.saveEdit(screen.editing, result)}
      />
    </>
  );
}
