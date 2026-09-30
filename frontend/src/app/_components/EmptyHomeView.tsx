'use client';

import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { EmptyHome, EMPTY_PRIMARY, EMPTY_SECONDARY } from '@/components/shared/EmptyHome';
import { useDeskKind } from '@/components/desk/deskUi';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { EMPTY_HOME } from '@/lib/firstRun';

/**
 * iPad/Mac detail pane before anything is recorded (the iPhone shows the same headline on
 * Home, without a Record button: its pill floats over every screen).
 */
export function EmptyHomeView() {
  const { openImportDialog } = useImportDialog();
  const { handleRecordingToggle } = useSidebar();
  const { isStartingRecording } = useGlobalRecordingControls();
  const { download } = useIosHome();
  const kind = useDeskKind();

  return (
    <EmptyHome device={kind} download={download}>
      <button type="button" onClick={handleRecordingToggle} disabled={isStartingRecording} className={EMPTY_PRIMARY}>
        <span aria-hidden className="h-[9px] w-[9px] rounded-full bg-signal" />
        <span>Record</span>
      </button>
      <button type="button" onClick={() => openImportDialog()} className={EMPTY_SECONDARY}>
        {EMPTY_HOME.importLabel}
      </button>
    </EmptyHome>
  );
}
