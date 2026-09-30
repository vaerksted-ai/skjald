"use client"
import { Suspense } from "react";
import { useSearchParams } from "next/navigation";
import { LoaderIcon } from "lucide-react";
import { useIsIOSPhone } from "@/hooks/usePlatform";
import { IosSessionScreen } from "@/components/ios/session/IosSessionScreen";
import { DeskSession } from "@/components/desk/DeskSession";

function tabFrom(tab: string | null): 'outcome' | 'transcript' | 'ask' {
  return tab === 'transcript' || tab === 'ask' ? tab : 'outcome';
}

function IosMeetingDetails() {
  const params = useSearchParams();
  const meetingId = params.get('id');
  if (!meetingId) return null;
  return (
    <IosSessionScreen
      key={meetingId}
      meetingId={meetingId}
      initialTab={tabFrom(params.get('tab'))}
      openSend={params.get('send') === '1'}
      focusLineId={params.get('line')}
    />
  );
}

/** iPad/Mac (v2): the session beside the sidebar timeline. */
function DeskMeetingDetails() {
  const params = useSearchParams();
  const meetingId = params.get('id');
  if (!meetingId) return null;
  return (
    <DeskSession
      key={meetingId}
      meetingId={meetingId}
      initialTab={tabFrom(params.get('tab'))}
      openSend={params.get('send') === '1'}
      openExport={params.get('export') === '1'}
      focusLineId={params.get('line')}
      writeOnOpen={params.get('source') === 'recording'}
    />
  );
}

export default function MeetingDetails() {
  const isIOSPhone = useIsIOSPhone();
  return (
    <Suspense fallback={
      <div className="flex items-center justify-center h-screen">
        <LoaderIcon className="animate-spin size-6" />
      </div>
    }>
      {isIOSPhone ? <IosMeetingDetails /> : <DeskMeetingDetails />}
    </Suspense>
  );
}
