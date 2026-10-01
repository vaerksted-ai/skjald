'use client';

import { useContext, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { load } from '@tauri-apps/plugin-store';
import { toast } from 'sonner';
import { AnalyticsContext } from '@/components/AnalyticsProvider';
import AnalyticsDataModal from '@/components/AnalyticsDataModal';
import { Analytics } from '@/lib/analytics';
import { ButtonRow, SwitchRow } from '../rows';

const ANALYTICS_DEFAULT_OFF_MIGRATION_KEY = 'analyticsDefaultOffMigrationV1';
const PRIVACY_POLICY_URL = 'https://github.com/vaerksted-ai/skjald/blob/main/PRIVACY_POLICY.md';

/**
 * "Share usage data" (the prototype said "anonymous"; the data carries a persistent random ID, so
 * the row says what it is). Off by default. Turning it on starts
 * analytics at once; turning it off first shows what is collected (AnalyticsDataModal) and
 * only then stops. While it is on, the user's random ID can be copied for a bug report.
 * Rows only, so it drops into any SettingsCard.
 */
export function UsageDataRow() {
  const { setIsAnalyticsOptedIn, isAnalyticsOptedIn } = useContext(AnalyticsContext);
  const [isProcessing, setIsProcessing] = useState(false);
  const [showModal, setShowModal] = useState(false);
  const [userId, setUserId] = useState('');

  // The ID exists only while analytics is on.
  useEffect(() => {
    if (!isAnalyticsOptedIn) {
      setUserId('');
      return;
    }
    let cancelled = false;
    Analytics.getPersistentUserId()
      .then((id) => {
        if (!cancelled) setUserId(id);
      })
      .catch((error) => console.error('Failed to load user ID:', error));
    return () => {
      cancelled = true;
    };
  }, [isAnalyticsOptedIn]);

  const copyUserId = async () => {
    if (!userId) return;
    try {
      await navigator.clipboard.writeText(userId);
      toast.success('User ID copied');
      await Analytics.track('user_id_copied', { user_id: userId });
    } catch (error) {
      console.error('Failed to copy user ID:', error);
    }
  };

  const performToggle = async (enabled: boolean) => {
    // Optimistic: the switch moves at once and goes back if saving fails.
    setIsAnalyticsOptedIn(enabled);
    setIsProcessing(true);
    try {
      const store = await load('analytics.json', { autoSave: false, defaults: { analyticsOptedIn: false } });
      await store.set('analyticsOptedIn', enabled);
      await store.set(ANALYTICS_DEFAULT_OFF_MIGRATION_KEY, true);
      await store.save();

      if (enabled) {
        // Same start-up as AnalyticsProvider.
        const id = await Analytics.getPersistentUserId();
        await Analytics.init();
        await Analytics.identify(id, {
          app_version: '0.4.1',
          platform: 'tauri',
          first_seen: new Date().toISOString(),
          os: navigator.platform,
        });
        await Analytics.startSession(id);
        await Analytics.trackAppStarted();
        try {
          await invoke('track_analytics_enabled');
        } catch (error) {
          console.error('Failed to track analytics enabled:', error);
        }
      } else {
        // Recorded before analytics is switched off.
        try {
          await invoke('track_analytics_disabled');
        } catch (error) {
          console.error('Failed to track analytics disabled:', error);
        }
        await Analytics.disable();
      }
    } catch (error) {
      console.error('Failed to toggle analytics:', error);
      setIsAnalyticsOptedIn(!enabled);
      toast.error('Could not change usage data sharing');
    } finally {
      setIsProcessing(false);
    }
  };

  const handleToggle = async (enabled: boolean) => {
    if (enabled) {
      await performToggle(true);
      return;
    }
    // Turning it off shows what is collected first, and waits for the confirmation.
    setShowModal(true);
    try {
      await invoke('track_analytics_transparency_viewed');
    } catch (error) {
      console.error('Failed to track transparency view:', error);
    }
  };

  const openPrivacyPolicy = () => {
    invoke('open_external_url', { url: PRIVACY_POLICY_URL }).catch((error) =>
      console.error('Failed to open privacy policy link:', error),
    );
  };

  return (
    <>
      <SwitchRow
        title="Share usage data"
        description="Never audio or text. Identified only by a random ID on this device."
        checked={isAnalyticsOptedIn}
        onCheckedChange={handleToggle}
        disabled={isProcessing}
      />
      {isAnalyticsOptedIn && userId && (
        <ButtonRow
          title="Your user ID"
          description={
            <>
              Share it when you report a problem.
              <span className="mt-1.5 block break-all font-mono text-[12px] text-ink-muted">{userId}</span>
            </>
          }
          actionLabel="Copy"
          onAction={copyUserId}
        />
      )}
      <ButtonRow
        title="Privacy policy"
        description="Your meetings, transcripts and recordings stay private and on this device."
        actionLabel="Open"
        onAction={openPrivacyPolicy}
      />
      <AnalyticsDataModal
        isOpen={showModal}
        onClose={() => setShowModal(false)}
        onConfirmDisable={() => {
          setShowModal(false);
          void performToggle(false);
        }}
      />
    </>
  );
}
