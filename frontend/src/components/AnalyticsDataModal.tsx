'use client';

import React from 'react';
import { Info, Shield } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';

interface AnalyticsDataModalProps {
  isOpen: boolean;
  onClose: () => void;
  onConfirmDisable: () => void;
}

export default function AnalyticsDataModal({ isOpen, onClose, onConfirmDisable }: AnalyticsDataModalProps) {
  return (
    <Dialog open={isOpen} onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent className="flex max-h-[90vh] max-w-2xl flex-col gap-0 overflow-hidden p-0">
        {/* Header */}
        <DialogHeader className="border-b border-hairline p-[26px] pb-5">
          <DialogTitle className="flex items-center gap-3">
            <Shield aria-hidden className="h-6 w-6 shrink-0 text-accent" />
            What Analytics Collects
          </DialogTitle>
          <DialogDescription className="sr-only">The usage data collected when analytics is enabled.</DialogDescription>
        </DialogHeader>

        {/* Content */}
        <div className="flex-1 space-y-6 overflow-y-auto p-[26px]">
          {/* Privacy Notice */}
          <div className="rounded-card border-[0.5px] border-ink/[0.14] bg-accent-soft p-4">
            <div className="flex items-start gap-3">
              <Info aria-hidden className="mt-0.5 h-5 w-5 shrink-0 text-accent" />
              <div className="text-sm text-ink">
                <p className="font-semibold mb-1">Your Privacy is Protected</p>
                <p>Analytics is off by default. If you enable it, we collect <strong>usage data only</strong>, identified by a random ID generated on your device (never your name, email or account). No meeting content, names, file paths, or personal information is ever collected.</p>
              </div>
            </div>
          </div>

          {/* Data Categories */}
          <div className="space-y-4">
            <h3 className="text-lg font-semibold text-ink">Data We Collect When Enabled:</h3>

            {/* Model Preferences */}
            <div className="rounded-card border border-hairline p-4">
              <h4 className="font-semibold text-ink mb-2">1. Model Preferences</h4>
              <ul className="text-sm text-ink-secondary space-y-1 ml-4">
                <li>• Transcription model (e.g., "Whisper large-v3", "Parakeet")</li>
                <li>• Summary model (e.g., "Llama 3.2", "Claude Sonnet")</li>
                <li>• Model provider (e.g., "Local", "Ollama", "OpenRouter")</li>
              </ul>
              <p className="text-xs text-ink-secondary mt-2 italic">Helps us understand which models users prefer</p>
            </div>

            {/* Meeting Metrics */}
            <div className="rounded-card border border-hairline p-4">
              <h4 className="font-semibold text-ink mb-2">2. Anonymous Meeting Metrics</h4>
              <ul className="text-sm text-ink-secondary space-y-1 ml-4">
                <li>• Recording duration (e.g., "125 seconds")</li>
                <li>• Pause duration (e.g., "5 seconds")</li>
                <li>• Number of transcript segments</li>
                <li>• Number of audio chunks processed</li>
              </ul>
              <p className="text-xs text-ink-secondary mt-2 italic">Helps us optimize performance and understand usage patterns</p>
            </div>

            {/* Device Types */}
            <div className="rounded-card border border-hairline p-4">
              <h4 className="font-semibold text-ink mb-2">3. Device Types (Not Names)</h4>
              <ul className="text-sm text-ink-secondary space-y-1 ml-4">
                <li>• Microphone type: "Bluetooth" or "Wired" or "Unknown"</li>
                <li>• System audio type: "Bluetooth" or "Wired" or "Unknown"</li>
              </ul>
              <p className="text-xs text-ink-secondary mt-2 italic">Helps us improve compatibility, NOT the actual device names</p>
            </div>

            {/* Usage Patterns */}
            <div className="rounded-card border border-hairline p-4">
              <h4 className="font-semibold text-ink mb-2">4. App Usage Patterns</h4>
              <ul className="text-sm text-ink-secondary space-y-1 ml-4">
                <li>• App started/stopped events</li>
                <li>• Session duration</li>
                <li>• Feature usage (e.g., "settings changed")</li>
                <li>• Error occurrences (helps us fix bugs)</li>
              </ul>
              <p className="text-xs text-ink-secondary mt-2 italic">Helps us improve user experience</p>
            </div>

            {/* Platform Info */}
            <div className="rounded-card border border-hairline p-4">
              <h4 className="font-semibold text-ink mb-2">5. Platform Information</h4>
              <ul className="text-sm text-ink-secondary space-y-1 ml-4">
                <li>• Operating system (e.g., "macOS", "Windows")</li>
                <li>• App version (automatically included in all events)</li>
                <li>• Architecture (e.g., "x86_64", "aarch64")</li>
              </ul>
              <p className="text-xs text-ink-secondary mt-2 italic">Helps us prioritize platform support</p>
            </div>
          </div>

          {/* What We DON'T Collect */}
          <div className="rounded-card border border-signal/[0.28] bg-signal/5 p-4">
            <h4 className="mb-2 font-semibold text-ink">What We DON'T Collect:</h4>
            <ul className="ml-4 space-y-1 text-sm text-ink-secondary">
              <li>• ❌ Meeting names or titles</li>
              <li>• ❌ File names, file paths, or meeting folders</li>
              <li>• ❌ Meeting transcripts or content</li>
              <li>• ❌ Audio recordings</li>
              <li>• ❌ Device names (only types: Bluetooth/Wired)</li>
              <li>• ❌ Personal information</li>
              <li>• ❌ Any identifiable data</li>
            </ul>
          </div>

          {/* Example Event */}
          <div className="rounded-card border border-hairline bg-surface p-4">
            <h4 className="font-semibold text-ink mb-2">Example Event:</h4>
            <pre className="text-xs text-ink-secondary overflow-x-auto">
              {`{
  "event": "meeting_ended",
  "app_version": "0.4.1",
  "transcription_provider": "parakeet",
  "transcription_model": "parakeet-tdt-0.6b-v3-int8",
  "summary_provider": "ollama",
  "summary_model": "llama3.2:latest",
  "total_duration_seconds": "125.5",
  "microphone_device_type": "Wired",
  "system_audio_device_type": "Bluetooth",
  "chunks_processed": "150",
  "had_fatal_error": "false"
}`}
            </pre>
          </div>
        </div>

        {/* Footer */}
        <DialogFooter className="flex-row items-center justify-between gap-4 border-t border-hairline bg-surface/60 p-[26px] pt-5 sm:justify-between">
          <Button variant="outline" onClick={onClose}>
            Keep Analytics Enabled
          </Button>
          <Button variant="destructive" onClick={onConfirmDisable}>
            Confirm: Disable Analytics
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
