'use client';

import React, { useState, useEffect, useLayoutEffect, useRef } from 'react';
import { Settings2, Mic, Database as DatabaseIcon, SparkleIcon, FlaskConical, Keyboard, Webhook, ChevronDown, ChevronUp } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { motion } from 'framer-motion';
import { TranscriptSettings } from '@/components/TranscriptSettings';
import { RecordingSettings } from '@/components/RecordingSettings';
import { PreferenceSettings } from '@/components/PreferenceSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';
import { BetaSettings } from '@/components/BetaSettings';
import { DictationSettings } from '@/components/DictationSettings';
import { WebhookSettings } from '@/components/WebhookSettings';
import { LocalApiSettings } from '@/components/LocalApiSettings';
import { CalendarSettings } from '@/components/CalendarSettings';
import { useConfig } from '@/contexts/ConfigContext';
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs';
import { IosSettingsScreen } from '@/components/ios/IosSettingsScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';

// Tabs configuration (constant)
const TABS = [
  { value: 'general', label: 'General', icon: Settings2 },
  { value: 'recording', label: 'Recordings', icon: Mic },
  { value: 'Transcriptionmodels', label: 'Transcription', icon: DatabaseIcon },
  { value: 'summaryModels', label: 'Summary', icon: SparkleIcon },
  { value: 'dictation', label: 'Dictation', icon: Keyboard },
  { value: 'integrations', label: 'Integrations', icon: Webhook },
  { value: 'beta', label: 'Beta', icon: FlaskConical }
] as const;

export default function SettingsPage() {
  const isIOSPhone = useIsIOSPhone();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();

  // Animation state for tabs
  const [activeTab, setActiveTab] = useState('general');
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [underlineStyle, setUnderlineStyle] = useState({ left: 0, width: 0 });
  const [showDeveloperSettings, setShowDeveloperSettings] = useState(false);

  // Load saved transcript configuration on mount
  useEffect(() => {
    const loadTranscriptConfig = async () => {
      try {
        const config = await invoke('api_get_transcript_config') as any;
        if (config) {
          console.log('Loaded saved transcript config:', config);
          setTranscriptModelConfig({
            provider: config.provider || 'localWhisper',
            model: config.model || 'large-v3',
            apiKey: config.apiKey || null
          });
        }
      } catch (error) {
        console.error('Failed to load transcript config:', error);
      }
    };
    loadTranscriptConfig();
  }, [setTranscriptModelConfig]);

  // Update underline position when active tab changes
  useLayoutEffect(() => {
    const activeIndex = TABS.findIndex(tab => tab.value === activeTab);
    const activeTabElement = tabRefs.current[activeIndex];

    if (activeTabElement) {
      const { offsetLeft, offsetWidth } = activeTabElement;
      setUnderlineStyle({ left: offsetLeft, width: offsetWidth });
    }
  }, [activeTab]);

  if (isIOSPhone) {
    return <IosSettingsScreen />;
  }

  return (
    <div className="h-screen bg-background flex flex-col overflow-x-hidden">
      {/* Fixed Header */}
      <div className="sticky top-0 z-10 bg-background border-b border-border">
        <div className="max-w-3xl mx-auto px-6 py-5">
          <div className="flex items-center gap-4">
            <h1 className="text-2xl font-semibold">Settings</h1>
          </div>
        </div>
      </div>

      {/* Scrollable Content */}
      <div
        className="flex-1 overflow-y-auto overflow-x-hidden min-w-0"
        style={{ scrollbarGutter: 'stable' }}
      >
        <div className="max-w-3xl mx-auto p-6 pt-6 min-w-0">
          {/* Tabs */}
          <Tabs value={activeTab} onValueChange={setActiveTab}>
            <div className="overflow-x-auto">
              <TabsList className="bg-transparent relative rounded-none border-b border-border p-0 h-auto w-max min-w-full">
                {TABS.map((tab, index) => {
                  const Icon = tab.icon;
                  return (
                    <TabsTrigger
                      key={tab.value}
                      value={tab.value}
                      ref={el => { tabRefs.current[index] = el }}
                      className="flex items-center gap-1.5 px-3 py-2 bg-transparent rounded-none border-0 data-[state=active]:bg-transparent data-[state=active]:text-blue-600 data-[state=active]:shadow-none text-muted-foreground hover:text-foreground relative z-10 whitespace-nowrap text-xs"
                    >
                      <Icon className="w-3.5 h-3.5" />
                      {tab.label}
                    </TabsTrigger>
                  );
                })}

                <motion.div
                  className="absolute bottom-0 z-20 h-0.5 bg-blue-600"
                  layoutId="underline"
                  style={{ left: underlineStyle.left, width: underlineStyle.width }}
                  transition={{ type: 'spring', stiffness: 400, damping: 40 }}
                />
              </TabsList>
            </div>

            <TabsContent value="general">
              <PreferenceSettings />
            </TabsContent>
            <TabsContent value="recording">
              <RecordingSettings />
            </TabsContent>
            <TabsContent value="Transcriptionmodels">
              <TranscriptSettings
                transcriptModelConfig={transcriptModelConfig}
                setTranscriptModelConfig={setTranscriptModelConfig}
              />
            </TabsContent>
            <TabsContent value="summaryModels">
              <SummaryModelSettings />
            </TabsContent>
            <TabsContent value="dictation">
              <DictationSettings />
            </TabsContent>
            <TabsContent value="integrations" className="mt-6 space-y-8">
              <div>
                <h3 className="text-sm font-medium text-muted-foreground mb-3">Calendar</h3>
                <div className="divide-y divide-border">
                  <CalendarSettings provider="google" />
                  <CalendarSettings provider="microsoft" />
                </div>
              </div>
              <div>
                <button
                  type="button"
                  onClick={() => setShowDeveloperSettings(!showDeveloperSettings)}
                  className="w-full flex items-center justify-between p-3 rounded-lg text-sm font-medium text-muted-foreground hover:bg-muted"
                >
                  <span>Developer Settings</span>
                  {showDeveloperSettings ? (
                    <ChevronUp className="h-4 w-4" />
                  ) : (
                    <ChevronDown className="h-4 w-4" />
                  )}
                </button>

                {showDeveloperSettings && (
                  <div className="p-3 pt-4 space-y-8">
                    <div>
                      <h3 className="text-sm font-medium text-muted-foreground mb-3">Webhooks</h3>
                      <WebhookSettings />
                    </div>
                    <div>
                      <h3 className="text-sm font-medium text-muted-foreground mb-3">Developer API</h3>
                      <LocalApiSettings />
                    </div>
                  </div>
                )}
              </div>
            </TabsContent>
            <TabsContent value="beta" className="mt-6">
              <BetaSettings />
            </TabsContent>
          </Tabs>
        </div>
      </div>
    </div>
  );
};
