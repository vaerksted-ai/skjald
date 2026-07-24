"use client"

import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Switch } from "./ui/switch"
import { FlaskConical, AlertCircle } from "lucide-react"
import { useConfig } from "@/contexts/ConfigContext"
import { SettingsGroup, SettingsRow } from "./settings/SettingsGroup"
import {
  BetaFeatureKey,
  BETA_FEATURE_NAMES,
  BETA_FEATURE_DESCRIPTIONS
} from "@/types/betaFeatures"

interface OllamaModel {
  name: string
  id: string
  size: string
  modified: string
}

interface AgentCommandConfig {
  enabled: boolean
  visionModel: string | null
  ollamaEndpoint: string | null
}

// Self-contained, unlike the generic `betaFeatures` toggles above: this feature has its
// own dedicated backend config (enabled + vision model, in the `agent_command_settings`
// table) rather than a plain boolean in `ConfigContext`, so it manages its own state.
function AgentCommandSettingsGroup() {
  const [loaded, setLoaded] = useState(false)
  const [enabled, setEnabled] = useState(false)
  const [visionModel, setVisionModel] = useState("")
  const [ollamaEndpoint, setOllamaEndpoint] = useState<string | null>(null)
  const [models, setModels] = useState<OllamaModel[]>([])
  const [loadingModels, setLoadingModels] = useState(false)

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const config = await invoke<AgentCommandConfig>("get_agent_command_config")
        if (cancelled) return
        setEnabled(config.enabled)
        setVisionModel(config.visionModel ?? "")
        setOllamaEndpoint(config.ollamaEndpoint)
      } catch (error) {
        console.error("Failed to load agent command config:", error)
      } finally {
        if (!cancelled) setLoaded(true)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    if (!enabled) return
    let cancelled = false
    setLoadingModels(true)
    void (async () => {
      try {
        const modelList = await invoke<OllamaModel[]>("get_ollama_models", {
          endpoint: ollamaEndpoint,
        })
        if (!cancelled) setModels(modelList)
      } catch (error) {
        console.error("Failed to load Ollama models:", error)
      } finally {
        if (!cancelled) setLoadingModels(false)
      }
    })()
    return () => {
      cancelled = true
    }
  }, [enabled, ollamaEndpoint])

  const handleToggle = (checked: boolean) => {
    setEnabled(checked)
    void invoke("save_agent_command_config", { enabled: checked, visionModel: visionModel || null })
  }

  const handleModelChange = (model: string) => {
    setVisionModel(model)
    void invoke("save_agent_command_config", { enabled, visionModel: model || null })
  }

  if (!loaded) return null

  return (
    <SettingsGroup title="Agent Command (Preview)">
      <SettingsRow
        title={
          <span className="flex items-center gap-2">
            <FlaskConical className="h-4 w-4 text-gray-600" />
            Voice-driven desktop actions
            <span className="px-2 py-0.5 text-xs font-medium bg-yellow-100 text-yellow-800 rounded-full">
              BETA
            </span>
          </span>
        }
        description="Speak a command from the HUD and a local vision model proposes, then performs, mouse/keyboard actions on your desktop. Experimental - review every proposed plan before accepting it."
        control={<Switch checked={enabled} onCheckedChange={handleToggle} />}
      />
      {enabled && (
        <SettingsRow
          title="Vision model"
          description={
            !loadingModels && models.length === 0
              ? "No local Ollama models found. See agent-sidecar/README.md to set one up."
              : "Local Ollama vision-language model used to read the screen and propose actions."
          }
          control={
            <select
              value={visionModel}
              onChange={(event) => handleModelChange(event.target.value)}
              disabled={loadingModels || models.length === 0}
              className="rounded-md border border-gray-200 px-2 py-1.5 text-sm text-gray-900"
            >
              <option value="">Select a model…</option>
              {models.map((model) => (
                <option key={model.id} value={model.name}>
                  {model.name}
                </option>
              ))}
            </select>
          }
        />
      )}
    </SettingsGroup>
  )
}

export function BetaSettings() {
  const { betaFeatures, toggleBetaFeature } = useConfig();

  // Define feature order for display (allows custom ordering)
  const featureOrder: BetaFeatureKey[] = ['importAndRetranscribe'];

  return (
    <div className="space-y-6">
      {/* Yellow Warning Banner */}
      <div className="flex items-start gap-3 p-4 bg-yellow-50 border border-yellow-200 rounded-lg">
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
                <FlaskConical className="h-4 w-4 text-gray-600" />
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

      <AgentCommandSettingsGroup />

      <p className="text-xs text-gray-400">
        When disabled, beta features will be hidden. Your existing meetings remain unaffected.
      </p>
    </div>
  );
}
