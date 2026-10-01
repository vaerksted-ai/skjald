'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { IosSpeakersScreen } from '@/components/ios/settings/IosSpeakersScreen';

function SpeakersPage() {
  const meetingId = useSearchParams().get('id');
  return <IosSpeakersScreen key={meetingId ?? 'all'} meetingId={meetingId} />;
}

/** Speakers: `?id=<meeting>` for one session's voices, none for every voice. */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <SpeakersPage />
    </Suspense>
  );
}
