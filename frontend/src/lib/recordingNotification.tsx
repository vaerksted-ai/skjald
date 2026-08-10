import { toast } from 'sonner';
import Analytics from '@/lib/analytics';

// Always shown, with no way to permanently dismiss it - this is a compliance notice, not a preference.
export async function showRecordingNotification(): Promise<void> {
  try {
    const toastId = toast.info('🔴 Recording Started', {
      description: (
        <div className="space-y-3 min-w-[280px]">
          <p className="text-sm font-medium text-foreground">
            Inform all participants this meeting is being recorded.
          </p>
          <button
            onClick={() => {
              Analytics.trackButtonClick('recording_notification_acknowledged', 'toast');
              toast.dismiss(toastId);
            }}
            className="w-full px-3 py-1.5 bg-primary text-primary-foreground text-xs rounded hover:bg-primary/90 transition-colors font-medium"
          >
            I've Notified Participants
          </button>
        </div>
      ),
      duration: 10000,
      position: 'bottom-right',
    });
  } catch (notificationError) {
    console.error('Failed to show recording notification:', notificationError);
    // Don't fail the recording if notification fails
  }
}
