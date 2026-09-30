'use client';

import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import {
  ModelConfig,
  ModelSettingsModal,
  type CustomOpenAIConfig,
  type StoredModelConfig,
} from '@/components/ModelSettingsModal';
import type { OutcomeProvider } from './settings/modelRows';

/**
 * Loads and saves the outcome model's configuration (Settings > Models > "Model") and keeps it in
 * step with the rest of the app through the `model-config-updated` event. The cards themselves
 * are ModelSettingsModal's.
 */
export function SummaryModelSettings({
  providers,
  deviceName,
}: {
  providers: readonly OutcomeProvider[];
  deviceName: string;
}) {
  const [modelConfig, setModelConfig] = useState<ModelConfig>({
    provider: 'ollama',
    model: 'llama3.2:latest',
    whisperModel: 'large-v3',
    apiKey: null,
    ollamaEndpoint: null
  });

  const fetchModelConfig = useCallback(async () => {
    try {
      const stored = await invoke<StoredModelConfig | null>('api_get_model_config');
      if (!stored || stored.provider === null) return;
      const config: ModelConfig = { ...stored, provider: stored.provider };

      // Fetch API key if not included and provider requires it
      if (config.provider !== 'ollama' && config.provider !== 'builtin-ai' && !config.apiKey) {
        try {
          config.apiKey = await invoke<string>('api_get_api_key', { provider: config.provider });
        } catch (err) {
          console.error('Failed to fetch API key:', err);
        }
      }
      // Fetch Custom OpenAI config if that's the active provider
      if (config.provider === 'custom-openai') {
        try {
          const custom = await invoke<CustomOpenAIConfig | null>('api_get_custom_openai_config');
          if (custom) {
            config.customOpenAIEndpoint = custom.endpoint || null;
            config.customOpenAIModel = custom.model || null;
            config.customOpenAIApiKey = custom.apiKey || null;
            config.maxTokens = custom.maxTokens || null;
            config.temperature = custom.temperature || null;
            config.topP = custom.topP || null;
            // For custom-openai, model field should match customOpenAIModel
            config.model = custom.model || config.model;
          }
        } catch (err) {
          console.error('Failed to fetch custom OpenAI config:', err);
        }
      }
      setModelConfig(config);
    } catch (error) {
      console.error('Failed to fetch model config:', error);
      toast.error('Failed to load model settings');
    }
  }, []);

  useEffect(() => {
    fetchModelConfig();
  }, [fetchModelConfig]);

  // Listen for model config updates from other components
  useEffect(() => {
    const setupListener = async () => {
      const { listen } = await import('@tauri-apps/api/event');
      return listen<ModelConfig>('model-config-updated', (event) => {
        setModelConfig(event.payload);
      });
    };

    let cleanup: (() => void) | undefined;
    setupListener().then((fn) => (cleanup = fn));

    return () => {
      cleanup?.();
    };
  }, []);

  const handleSaveModelConfig = async (config: ModelConfig) => {
    try {
      await invoke('api_save_model_config', {
        provider: config.provider,
        model: config.model,
        whisperModel: config.whisperModel,
        apiKey: config.apiKey,
        ollamaEndpoint: config.ollamaEndpoint,
      });

      setModelConfig(config);

      // Emit event to sync other components
      const { emit } = await import('@tauri-apps/api/event');
      await emit('model-config-updated', config);

      toast.success('Model settings saved successfully');
    } catch (error) {
      console.error('Error saving model config:', error);
      toast.error('Failed to save model settings');
    }
  };

  return (
    <ModelSettingsModal
      modelConfig={modelConfig}
      setModelConfig={setModelConfig}
      onSave={handleSaveModelConfig}
      skipInitialFetch={true}
      providers={providers}
      deviceName={deviceName}
    />
  );
}
