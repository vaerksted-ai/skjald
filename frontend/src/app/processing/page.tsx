'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { IosProcessingScreen } from '@/components/ios/recording/IosProcessingScreen';

function ProcessingPage() {
  const meetingId = useSearchParams().get('id');
  if (!meetingId) return null;
  return <IosProcessingScreen meetingId={meetingId} />;
}

/** Processing after a recording is saved (iPhone). Query: `?id=<meeting id>`. */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <ProcessingPage />
    </Suspense>
  );
}
