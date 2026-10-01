'use client';

import { Suspense, useEffect } from 'react';
import { useRouter, useSearchParams } from 'next/navigation';
import { useImportDialog } from '@/contexts/ImportDialogContext';

/** A file handed over lands here; the import itself is the sheet (v5), so open it and go back Home. */
function ImportPage() {
  const router = useRouter();
  const path = useSearchParams().get('path');
  const { openImportDialog } = useImportDialog();
  useEffect(() => {
    openImportDialog(path);
    router.replace('/');
  }, [path, openImportDialog, router]);
  return null;
}

/** Import (phone): query `?path=` for a file handed over. */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <ImportPage />
    </Suspense>
  );
}
