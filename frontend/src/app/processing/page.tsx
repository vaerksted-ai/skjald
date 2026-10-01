'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { IosProcessingScreen } from '@/components/ios/recording/IosProcessingScreen';

function ProcessingPage() {
  const meetingId = useSearchParams().get('id');
  if (!meetingId) return null;
  return <IosProcessingScreen meetingId={meetingId} />;
}

/**
 * After a recording is saved or a file imported, on every device: Processing, or the
 * failed-transcription screen when the transcript stops early. Query: `?id=<meeting id>`.
 */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <ProcessingPage />
    </Suspense>
  );
}
