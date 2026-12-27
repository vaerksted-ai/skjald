'use client';

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { Pause, Play, Search, Square, Upload } from 'lucide-react';
import { SlidersIcon } from '@/components/brand/SlidersIcon';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { callAudioRowState } from '@/lib/recordingSettings';
import { MAX_EXPECTED_SPEAKERS, readExpectedSpeakerCount, writeExpectedSpeakerCount } from '@/lib/expectedSpeakerCount';
import { permissionService, type CallAudioPermission } from '@/services/permissionService';
import { TimelineSession } from '@/lib/timeline';
import { Wordmark } from '@/components/brand/Logo';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { HomeList } from '@/components/ios/home/HomeList';
import { HomeSearchField } from '@/components/ios/home/HomeSearchField';
import { IosSearchResults } from '@/components/ios/IosSearchResults';
import { BlipDot, formatClock, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { DeskKind } from './deskUi';

/** The list, or the search results while the field has text. Needs the search params, so it sits under Suspense. */
function SidebarList({ search }: { search: string | null }) {
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  const selectedId = pathname.startsWith('/meeting-details') ? params.get('id') : null;
  if (search !== null) return <IosSearchResults query={search} compact />;
  const open = (s: TimelineSession) => router.push(`/meeting-details?id=${encodeURIComponent(s.id)}`);
  return <HomeList compact selectedId={selectedId} onOpen={open} />;
}

/**
 * Shown above Record when it cannot work fully: no microphone at all, or (Mac) no permission to
 * record system audio, so a call's far end would not be heard. That permission is macOS's
 * "System Audio Recording", read from the core, not Screen Recording. Both are read again when
 * the window regains focus, because the answer is given in another window; nothing is asked of
 * the person otherwise.
 */
function PermissionCard({ kind }: { kind: 'mac' | 'ipad' | 'other' }) {
  const { hasMicrophone, isChecking, checkPermissions } = usePermissionCheck();
  const [callAudio, setCallAudio] = useState<CallAudioPermission | null>(null);
  const [asking, setAsking] = useState(false);
  const readCallAudio = useCallback(() => {
    if (kind !== 'mac') return;
    permissionService
      .getCallAudio()
      .then(setCallAudio)
      .catch((error) => console.error('Failed to read the call audio permission:', error));
  }, [kind]);
  useEffect(() => {
    readCallAudio();
  }, [readCallAudio]);
  // Coming back from System Settings: look again.
  const recheck = useRef(() => {});
  recheck.current = () => {
    void checkPermissions();
    readCallAudio();
  };
  useEffect(() => {
    const onFocus = () => recheck.current();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);
  // Hide only until the first answer; a recheck keeps showing the last one.
  const answered = useRef(false);
  if (!isChecking) answered.current = true;
  if (!answered.current) return null;
  const noMic = !hasMicrophone;
  const systemState = kind === 'mac' ? callAudioRowState(callAudio) : 'hidden';
  const noSystem = systemState === 'allow' || systemState === 'open-settings';
  if (!noMic && !noSystem) return null;

  const askSystemAudio = async () => {
    setAsking(true);
    try {
      // Raises the system prompt; if it was refused before, opens System Settings instead.
      setCallAudio(await permissionService.requestCallAudio());
    } catch (error) {
      console.error('Failed to request the call audio permission:', error);
    } finally {
      setAsking(false);
    }
  };
  const linkButton =
    'inline-flex min-h-11 items-center text-[0.7812rem] font-semibold text-accent hover:text-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50';

  return (
    // Opaque: the card sits above the dock's fade, where the list would otherwise show through it.
    // The pink tint is a flat gradient layered over the app background (`--bg`, the colour the fade ends on).
    <div
      role="status"
      className="mb-2.5 rounded-[14px] border-[0.5px] border-signal/30 bg-[rgb(var(--bg))] bg-[linear-gradient(rgb(var(--signal)/0.06),rgb(var(--signal)/0.06))] px-3 pb-0.5 pt-2.5"
    >
      <div className="text-[0.8438rem] font-semibold text-ink">
        {noMic ? 'No microphone available' : 'Calls will not be recorded'}
      </div>
      <p className="mt-0.5 text-[0.7812rem] leading-[1.45] text-ink-secondary">
        {noMic
          ? `Skjald cannot hear the room. Connect a microphone${kind === 'mac' ? ', or allow Skjald under Privacy › Microphone' : ''}.`
          : systemState === 'allow'
            ? 'Only the room mic is heard. Allow system audio for Skjald to capture the other side of a call.'
            : 'Only the room mic is heard. System audio is off for Skjald; turn it on in System Settings to capture the other side of a call.'}
      </p>
      <div className="mt-1 flex gap-4">
        {noMic && kind === 'mac' && (
          <button
            type="button"
            onClick={() => invoke('open_system_settings', { preferencePane: 'Privacy_Microphone' }).catch(() => {})}
            className={linkButton}
          >
            Open System Settings
          </button>
        )}
        {!noMic && (
          <button type="button" onClick={() => void askSystemAudio()} disabled={asking} className={linkButton}>
            {systemState === 'allow' ? 'Allow system audio' : 'Open System Settings'}
          </button>
        )}
        <button type="button" onClick={() => recheck.current()} className={linkButton}>
          Recheck
        </button>
      </div>
    </div>
  );
}

/** The dock is Record alone at least this tall; the permission card and the recording bar make it taller. */
const DOCK_MIN_PAD = 110;

/**
 * The iPad/Mac sidebar (design handoff v5): the Home list (Today, groups, folded months,
 * inline search) in a 340 px column, flat on the ground. The header is the wordmark, a
 * search icon and Settings; search opens the inline field in place of the wordmark. At
 * the foot, over a fade the list scrolls under, sits the sunset Record pill (with the
 * ⌘R hint on the Mac) and the glass import button. While recording the pill becomes the
 * running timer with Pause and Stop.
 */
export function DeskSidebar({
  searchRef,
  kind,
}: {
  searchRef: React.RefObject<HTMLInputElement>;
  kind: DeskKind;
}) {
  const router = useRouter();
  const pathname = usePathname();
  const { search, setSearch } = useIosHome();
  const { handleRecordingToggle } = useSidebar();
  const { openImportDialog } = useImportDialog();
  const { isRecording, isPaused, activeDuration, status } = useRecordingState();
  // Starting, stopping or saving: another recording must not begin yet.
  const busy = [
    RecordingStatus.STARTING,
    RecordingStatus.STOPPING,
    RecordingStatus.PROCESSING_TRANSCRIPTS,
    RecordingStatus.SAVING,
  ].includes(status);
  const { pauseRecording, resumeRecording, stopRecording, isStopping, isPausing, isResuming, isStartingRecording } =
    useGlobalRecordingControls();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const mac = kind === 'mac';
  const ipad = kind === 'ipad';
  // How many people are expected in the take about to start. Auto unless the person says otherwise.
  const [expectedSpeakers, setExpectedSpeakers] = useState<number | null>(() => readExpectedSpeakerCount());
  useEffect(() => {
    // The take was saved (or not started): fall back to auto for the next one.
    if (!isRecording) setExpectedSpeakers(readExpectedSpeakerCount());
  }, [isRecording]);
  const settingsOpen = pathname.startsWith('/settings');
  const searchOpen = search !== null;

  // The permission card can make the floating dock taller than Record alone; keep the
  // list's last row clear of it.
  const dockRef = useRef<HTMLDivElement>(null);
  const [dockHeight, setDockHeight] = useState(DOCK_MIN_PAD);
  useEffect(() => {
    const el = dockRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => setDockHeight(Math.max(DOCK_MIN_PAD, Math.ceil(el.offsetHeight)));
    measure();
    const observer = new ResizeObserver(measure);
    // Border box, so a padding change (safe-area insets) is seen as well as content growth.
    observer.observe(el, { box: 'border-box' });
    return () => observer.disconnect();
  }, []);

  const saving = [RecordingStatus.STOPPING, RecordingStatus.PROCESSING_TRANSCRIPTS, RecordingStatus.SAVING].includes(
    status,
  );
  // The small controls are compact as drawn; the invisible ::before lifts each hit area to 44 px.
  const smallButton =
    'press relative flex h-9 w-9 items-center justify-center rounded-full before:absolute before:-inset-1 disabled:opacity-50';

  return (
    <aside
      className={`relative flex w-[340px] shrink-0 flex-col overflow-hidden ${
        mac ? 'pt-2.5' : ipad ? 'pt-11' : 'pt-4'
      }`}
    >
      <div className="flex min-h-11 items-center justify-between gap-2.5 px-[30px]">
        {searchOpen ? (
          <HomeSearchField compact inputRef={searchRef} />
        ) : (
          <>
            <Wordmark size={28} />
            <span className="flex gap-1">
              <button
                type="button"
                aria-label="Search"
                onClick={() => setSearch('')}
                className="flex h-11 w-11 items-center justify-center rounded-full text-ink-muted transition-colors hover:text-cyan"
              >
                <Search aria-hidden className="h-[17px] w-[17px]" strokeWidth={2} />
              </button>
              <button
                type="button"
                aria-label="Settings"
                aria-pressed={settingsOpen}
                onClick={() => router.push(settingsOpen ? '/' : '/settings')}
                className={`glass press flex h-11 w-11 items-center justify-center text-fg transition-colors hover:border-cyan ${
                  settingsOpen ? 'border-cyan' : ''
                }`}
              >
                <SlidersIcon className="h-[17px] w-[17px]" />
              </button>
            </span>
          </>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-[30px]" style={{ paddingBottom: dockHeight }}>
        <React.Suspense fallback={null}>
          <SidebarList search={search} />
        </React.Suspense>
      </div>

      {/* Record floats over the list, which scrolls under this fade. */}
      <div
        ref={dockRef}
        className="scroll-edge-bottom pointer-events-none absolute inset-x-0 bottom-0 z-[5] px-[30px] pb-[30px] pt-11"
      >
        <div className="pointer-events-auto flex flex-col gap-2.5">
          {saving ? (
            // After Stop: nothing to pause or stop any more; the detail pane shows the steps.
            <button
              type="button"
              onClick={() => router.push('/')}
              className="glass flex min-h-[54px] w-full items-center gap-3 px-5 text-left"
            >
              <span
                aria-hidden
                className="h-3.5 w-3.5 shrink-0 animate-spinner rounded-full border-[2.2px] border-cyan border-r-transparent"
              />
              <span className="flex-1 text-[0.875rem] font-semibold text-fg">Saving the session…</span>
            </button>
          ) : isRecording ? (
            <div className="glass flex min-h-[54px] items-center gap-3 py-1.5 pl-5 pr-2">
              {/* The timer leads back to the recording view from a session or Settings. */}
              <button
                type="button"
                onClick={() => router.push('/')}
                aria-label="Show the recording"
                className="flex min-h-11 flex-1 items-center gap-3 text-left"
              >
                <BlipDot className="text-signal" pulsing={!isPaused} />
                <span className="font-mono text-[0.9375rem] tabular-nums text-fg">{formatClock(seconds)}</span>
              </button>
              <button
                type="button"
                onClick={isPaused ? resumeRecording : pauseRecording}
                disabled={isPausing || isResuming || isStopping}
                aria-label={isPaused ? 'Resume' : 'Pause'}
                className={`${smallButton} text-fg hover:bg-hover`}
              >
                {isPaused ? (
                  <Play aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
                ) : (
                  <Pause aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
                )}
              </button>
              <button
                type="button"
                onClick={stopRecording}
                disabled={isStopping || isStartingRecording}
                aria-label="Stop"
                className={`${smallButton} bg-sunset text-on-sunset`}
              >
                <Square aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
              </button>
            </div>
          ) : (
            <>
              {/* Linux has no permission prompts to point at. */}
              {!(kind === 'other' && typeof navigator !== 'undefined' && /Linux/.test(navigator.userAgent)) && (
                <PermissionCard kind={kind} />
              )}
              {/* Before Record on the Mac: how many voices to expect. Auto keeps the old behaviour. */}
              {mac && (
                <label className="glass flex min-h-[44px] items-center justify-between gap-2 rounded-full px-4 text-[0.8125rem] text-ink-secondary">
                  <span>People in the room</span>
                  <select
                    aria-label="How many people are in the room"
                    value={expectedSpeakers ?? ''}
                    onChange={(event) => {
                      const count = event.target.value ? Number(event.target.value) : null;
                      setExpectedSpeakers(count);
                      writeExpectedSpeakerCount(count);
                    }}
                    className="bg-transparent text-[0.8125rem] font-semibold text-ink outline-none"
                  >
                    <option value="">Auto</option>
                    {Array.from({ length: MAX_EXPECTED_SPEAKERS - 1 }, (_, i) => i + 2).map((count) => (
                      <option key={count} value={count}>
                        {count}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <div className="flex gap-2.5">
                <button
                  type="button"
                  onClick={handleRecordingToggle}
                  disabled={isStartingRecording || busy}
                  className="flex min-h-[54px] flex-1 animate-glow items-center justify-center gap-2.5 rounded-full bg-sunset-deep text-[1rem] font-semibold text-on-sunset transition-transform active:scale-[0.97] disabled:opacity-60"
                >
                  <span aria-hidden className="h-[9px] w-[9px] rounded-full bg-on-sunset" />
                  <span>Record</span>
                  {mac && <span className="font-mono text-[0.75rem] opacity-70">⌘R</span>}
                </button>
                <button
                  type="button"
                  onClick={() => openImportDialog()}
                  aria-label="Bring a recording"
                  className="glass flex h-[54px] w-[54px] shrink-0 items-center justify-center text-cyan transition-colors hover:border-cyan"
                >
                  <Upload aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </aside>
  );
}
