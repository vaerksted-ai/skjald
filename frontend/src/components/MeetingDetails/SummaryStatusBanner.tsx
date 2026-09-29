type SummaryStatus = 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';

interface SummaryStatusBannerProps {
  status: SummaryStatus;
  message: string;
  error?: string | null;
}

// 'completed' is what a meeting restores to whenever it has saved notes or a summary, so it
// says nothing new; a generation that finishes while you watch is announced by its toast.
export function SummaryStatusBanner({ status, message, error }: SummaryStatusBannerProps) {
  if (status === 'idle' || status === 'completed') return null;
  const isError = status === 'error';
  return (
    <div
      role={isError ? 'alert' : 'status'}
      className={`mx-9 mt-4 mb-8 rounded-lg p-4 ${isError ? 'bg-destructive/10 text-destructive' : 'bg-accent/10 text-accent'}`}
    >
      <p className="text-sm font-medium">{message}</p>
      {isError && error && <p className="mt-1 text-sm">{error}</p>}
    </div>
  );
}
