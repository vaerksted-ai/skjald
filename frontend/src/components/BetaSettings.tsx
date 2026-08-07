"use client"

import { Switch } from "./ui/switch"
import { FlaskConical, AlertCircle } from "lucide-react"
import { useConfig } from "@/contexts/ConfigContext"
import { SettingsGroup, SettingsRow } from "./settings/SettingsGroup"
import { cn } from "@/lib/utils"
import { useIsIOSPhone } from "@/hooks/usePlatform"
import {
  BetaFeatureKey,
  BETA_FEATURE_NAMES,
  BETA_FEATURE_DESCRIPTIONS
} from "@/types/betaFeatures"

export function BetaSettings() {
  const isIOSPhone = useIsIOSPhone();
  const { betaFeatures, toggleBetaFeature } = useConfig();

  // Define feature order for display (allows custom ordering)
  const featureOrder: BetaFeatureKey[] = ['importAndRetranscribe'];

  return (
    <div className="space-y-6">
      {/* Yellow Warning Banner */}
      <div
        className={cn(
          'flex items-start gap-3 p-4 bg-yellow-50 border border-yellow-200',
          isIOSPhone ? 'rounded-2xl' : 'rounded-lg'
        )}
      >
        <AlertCircle className="h-5 w-5 text-yellow-600 flex-shrink-0 mt-0.5" />
        <div className="text-sm text-yellow-800">
          <p className="font-medium">Beta Features</p>
          <p className="mt-1">
            These features are still being tested. You may encounter issues, and we appreciate your feedback.
          </p>
        </div>
      </div>

      <SettingsGroup title="Experimental">
        {featureOrder.map((featureKey) => (
          <SettingsRow
            key={featureKey}
            title={
              <span className="flex items-center gap-2">
                <FlaskConical className="h-4 w-4 text-muted-foreground" />
                {BETA_FEATURE_NAMES[featureKey]}
                <span className="px-2 py-0.5 text-xs font-medium bg-yellow-100 text-yellow-800 rounded-full">
                  BETA
                </span>
              </span>
            }
            description={BETA_FEATURE_DESCRIPTIONS[featureKey]}
            control={
              <Switch
                checked={betaFeatures[featureKey]}
                onCheckedChange={(checked) => toggleBetaFeature(featureKey, checked)}
              />
            }
          />
        ))}
      </SettingsGroup>

      <p className="text-xs text-muted-foreground">
        When disabled, beta features will be hidden. Your existing meetings remain unaffected.
      </p>
    </div>
  );
}
